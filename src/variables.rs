//! Workspace variables: what is committed, what stays private, and how names resolve.
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type Variables = BTreeMap<String, String>;

/// Variables shared by all environments. `private` lists names whose values are
/// kept in the private file, so teammates can see what they need to fill in.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Shared {
    pub variables: Variables,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub private: Vec<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Environment {
    pub name: String,
    /// Ask before sending requests that can change data.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub protected: bool,
    pub variables: Variables,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub private: Vec<String>,
}
impl Environment {
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub value: String,
    /// The value must not appear in anything meant for sharing.
    pub private: bool,
}
/// A snapshot of every variable visible in one environment, most specific first.
#[derive(Clone, Debug, Default)]
pub struct Lookup {
    pub layers: Vec<Layer>,
    /// Private names without a value on this machine.
    pub unset: Vec<String>,
    /// Names that only other environments define, with one of those environments.
    pub elsewhere: BTreeMap<String, String>,
    pub environment: String,
}
#[derive(Clone, Debug, Default)]
pub struct Layer {
    pub values: Variables,
    pub private: bool,
}
impl Lookup {
    #[cfg(test)]
    pub fn of(values: &[(&str, &str)]) -> Self {
        Self {
            layers: vec![Layer {
                values: values
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
                private: false,
            }],
            ..Self::default()
        }
    }
    /// Workspace values win over process environment variables. Values from the
    /// process are treated as private because they usually hold credentials.
    pub fn get(&self, name: &str) -> Option<Found> {
        self.layers
            .iter()
            .find_map(|layer| {
                layer.values.get(name).map(|value| Found {
                    value: value.clone(),
                    private: layer.private,
                })
            })
            .or_else(|| {
                // Names that the operating system cannot represent make `var` fail, not panic.
                std::env::var(name).ok().map(|value| Found {
                    value,
                    private: true,
                })
            })
    }
    pub fn resolve(&self, input: &str) -> Result<String> {
        let mut output = String::new();
        for part in parts(input)? {
            match part {
                Part::Text(text) => output.push_str(text),
                Part::Variable(name) => output.push_str(&self.require(name)?.value),
            }
        }
        Ok(output)
    }
    pub fn require(&self, name: &str) -> Result<Found> {
        if let Some(found) = self.get(name) {
            return Ok(found);
        }
        if self.unset.iter().any(|unset| unset == name) {
            bail!("Private variable {name} has no value on this machine; set it with F3");
        }
        if let Some(other) = self.elsewhere.get(name) {
            bail!(
                "Undefined variable in {}: {name} (only {other} defines it)",
                self.environment
            );
        }
        bail!("Undefined variable: {name}")
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum Part<'a> {
    Text(&'a str),
    Variable(&'a str),
}
/// Splits a template once, which keeps braces inside substituted values literal.
pub fn parts(input: &str) -> Result<Vec<Part<'_>>> {
    let mut parts = vec![];
    let mut rest = input;
    while let Some(start) = rest.find("{{") {
        if start > 0 {
            parts.push(Part::Text(&rest[..start]));
        }
        rest = &rest[start + 2..];
        let end = rest.find("}}").context("Unclosed variable (expected }})")?;
        parts.push(Part::Variable(rest[..end].trim()));
        rest = &rest[end + 2..];
    }
    if !rest.is_empty() {
        parts.push(Part::Text(rest));
    }
    Ok(parts)
}
pub fn check_name(name: &str) -> Result<()> {
    if name.is_empty() || name.trim() != name || name.contains(['{', '}', '\n']) {
        bail!("Invalid variable name {name:?}: use a name without braces or outer spaces");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn substitution_is_strict_single_pass_and_unicode_safe() {
        let lookup = Lookup::of(&[("host", "世界"), ("secret", "{{literal}}")]);
        assert_eq!(
            lookup.resolve("https://{{ host }}/{{secret}}").unwrap(),
            "https://世界/{{literal}}"
        );
        assert!(lookup.resolve("{{missing}}").is_err());
        assert!(lookup.resolve("{{host").is_err());
        assert_eq!(lookup.resolve("").unwrap(), "");
    }
    #[test]
    fn specific_layers_win_and_process_values_come_last() {
        let layer = |name: &str, value: &str, private| Layer {
            values: Variables::from([(name.into(), value.into())]),
            private,
        };
        let lookup = Lookup {
            layers: vec![layer("a", "private", true), layer("a", "team", false)],
            ..Lookup::default()
        };
        assert_eq!(lookup.get("a").unwrap().value, "private");
        assert!(lookup.get("a").unwrap().private);
        assert!(lookup.get("PATH").unwrap().private);
        assert_eq!(
            Lookup::of(&[("PATH", "workspace")]).get("PATH").unwrap(),
            Found {
                value: "workspace".into(),
                private: false
            }
        );
        assert!(lookup.get("").is_none());
        assert!(lookup.get("a=b\0").is_none());
    }
    #[test]
    fn missing_variables_explain_where_to_look() {
        let lookup = Lookup {
            unset: vec!["token".into()],
            elsewhere: BTreeMap::from([("host".into(), "Local".into())]),
            environment: "Staging".into(),
            ..Lookup::default()
        };
        let error = |name: &str| lookup.require(name).unwrap_err().to_string();
        assert!(error("token").contains("no value on this machine"));
        assert!(error("host").contains("in Staging") && error("host").contains("only Local"));
        assert!(error("other").contains("Undefined variable: other"));
    }
}
