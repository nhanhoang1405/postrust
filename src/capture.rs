//! Rules that copy values from a response into variables, one per line:
//! `token = data.access_token` or `location = header:Location`.
use crate::variables::check_name;
use anyhow::{Context, Result, bail};
use serde_json::value::RawValue;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub variable: String,
    source: Source,
}
#[derive(Clone, Debug, PartialEq)]
enum Source {
    Header(String),
    Body(Vec<Step>),
}
#[derive(Clone, Debug, PartialEq)]
enum Step {
    Key(String),
    Index(usize),
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Captured {
    pub values: Vec<(String, String)>,
    /// Why some rules found nothing. Their variables keep the old value.
    pub problems: Vec<String>,
}
/// Reads the rules of a request. Blank lines and `#` comments are ignored.
pub fn parse(text: &str) -> Result<Vec<Rule>> {
    text.lines()
        .enumerate()
        .map(|(index, line)| (index + 1, line.trim()))
        .filter(|(_, line)| !line.is_empty() && !line.starts_with('#'))
        .map(|(number, line)| rule(line).with_context(|| format!("Capture line {number}")))
        .collect()
}
fn rule(line: &str) -> Result<Rule> {
    let (variable, source) = line
        .split_once('=')
        .context("use variable = field.path or variable = header:Name")?;
    let (variable, source) = (variable.trim(), source.trim());
    check_name(variable)?;
    let source = match source.split_once(':') {
        Some((kind, name)) if kind.trim().eq_ignore_ascii_case("header") => {
            let name = name.trim();
            if name.is_empty() {
                bail!("enter a header name after header:");
            }
            Source::Header(name.into())
        }
        _ => Source::Body(path(source)?),
    };
    Ok(Rule {
        variable: variable.into(),
        source,
    })
}
/// Parses `a.b[0]["any key"]`. A leading `$` stands for the whole document.
fn path(source: &str) -> Result<Vec<Step>> {
    let whole = source.starts_with('$');
    let mut rest = source.strip_prefix('$').unwrap_or(source);
    if rest.is_empty() && !whole {
        bail!("enter the field to capture");
    }
    let mut steps = vec![];
    while !rest.is_empty() {
        if let Some(inside) = rest.strip_prefix('[') {
            let quote = inside.chars().next().filter(|c| matches!(c, '"' | '\''));
            let (step, after) = if let Some(quote) = quote {
                let (key, after) = inside[1..]
                    .split_once(quote)
                    .context("unclosed quote in path")?;
                (Step::Key(key.into()), after.trim_start())
            } else {
                let end = inside.find(']').context("missing ] in path")?;
                let number = inside[..end].trim();
                let index = number
                    .parse()
                    .with_context(|| format!("[{number}] is not a list position"))?;
                (Step::Index(index), &inside[end..])
            };
            rest = after.strip_prefix(']').context("missing ] in path")?;
            steps.push(step);
        } else {
            // A dot separates fields; the first field needs none.
            let field = match rest.strip_prefix('.') {
                Some(field) if whole || !steps.is_empty() => field,
                None if steps.is_empty() && !whole => rest,
                _ => bail!("unexpected {rest:?} in path"),
            };
            let end = field.find(['.', '[']).unwrap_or(field.len());
            let key = field[..end].trim();
            if key.is_empty() {
                bail!("empty field name in path");
            }
            steps.push(Step::Key(key.into()));
            rest = &field[end..];
        }
    }
    Ok(steps)
}
/// Applies the rules to a response.
pub fn run(rules: &[Rule], headers: &[(String, String)], body: &[u8]) -> Captured {
    let mut captured = Captured::default();
    for rule in rules {
        let value = match &rule.source {
            Source::Header(name) => headers
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.trim().to_string())
                .with_context(|| format!("no {name} header")),
            Source::Body(steps) => field(body, steps),
        };
        match value {
            Ok(value) => captured.values.push((rule.variable.clone(), value)),
            Err(error) => captured
                .problems
                .push(format!("{} ({error:#})", rule.variable)),
        }
    }
    captured
}
/// Finds a value without converting it, so that numbers keep their exact text.
fn field(body: &[u8], steps: &[Step]) -> Result<String> {
    let text = std::str::from_utf8(body)
        .ok()
        .context("the response is not JSON")?;
    let mut value: &RawValue = serde_json::from_str(text)
        .ok()
        .context("the response is not complete JSON")?;
    for step in steps {
        value = match step {
            Step::Key(key) => serde_json::from_str::<BTreeMap<String, &RawValue>>(value.get())
                .ok()
                .and_then(|fields| fields.get(key).copied())
                .with_context(|| format!("no field {key}"))?,
            Step::Index(index) => serde_json::from_str::<Vec<&RawValue>>(value.get())
                .ok()
                .and_then(|items| items.get(*index).copied())
                .with_context(|| format!("no item [{index}]"))?,
        };
    }
    match value.get() {
        "null" => bail!("the value is null"),
        text if text.starts_with('"') => {
            serde_json::from_str(text).context("the text cannot be read")
        }
        text => Ok(text.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn capture(rules: &str, body: &str) -> Captured {
        let headers = [("Location".into(), " /users/7 ".into())];
        run(&parse(rules).unwrap(), &headers, body.as_bytes())
    }
    #[test]
    fn captures_fields_items_quoted_keys_and_headers_exactly() {
        let body = r#"{"access_token":"a\"b世界","data":{"items":[{"id":12345678901234567890123},{"id":1.50}],"a.b":true,"[x]":{"k": [1, 2]}}}"#;
        let rules = "# comment\n\ntoken = access_token\nfirst = data.items[0].id\nsecond=$.data.items[1].id\nflag = data[\"a.b\"]\nlist = data['[x]'].k\nwhere = Header: location";
        let captured = capture(rules, body);
        assert_eq!(captured.problems, [""; 0]);
        let expected = [
            ("token", "a\"b世界"),
            ("first", "12345678901234567890123"),
            ("second", "1.50"),
            ("flag", "true"),
            ("list", "[1, 2]"),
            ("where", "/users/7"),
        ];
        assert_eq!(
            captured.values,
            expected.map(|(k, v)| (k.to_string(), v.to_string()))
        );
        assert_eq!(capture("all = $", "[1]").values[0].1, "[1]");
        assert_eq!(capture("x = [1][0]", "[0,[5]]").values[0].1, "5");
    }
    #[test]
    fn missing_values_are_explained_and_do_not_stop_other_rules() {
        let captured = capture(
            "a = missing\nb = list[3]\nc = empty\nd = header:X-None\ne = ok.deeper\nf = ok",
            r#"{"list":[1],"empty":null,"ok":"yes"}"#,
        );
        assert_eq!(captured.values, [("f".to_string(), "yes".to_string())]);
        assert_eq!(
            captured.problems,
            [
                "a (no field missing)",
                "b (no item [3])",
                "c (the value is null)",
                "d (no X-None header)",
                "e (no field deeper)",
            ]
        );
        for body in ["<html>", "{\"a\":1", ""] {
            assert!(capture("a = a", body).problems[0].contains("not complete JSON"));
        }
    }
    #[test]
    fn mistakes_in_rules_name_the_line() {
        for (rule, message) in [
            ("token", "use variable"),
            ("= a", "Invalid variable name"),
            ("a =", "enter the field"),
            ("a = b..c", "empty field name"),
            ("a = b[x]", "not a list position"),
            ("a = b[-1]", "not a list position"),
            ("a = b[0", "missing ]"),
            ("a = b['x", "unclosed quote"),
            ("a = b[0]c", "unexpected"),
            ("a = .b", "unexpected"),
            ("a = $b", "unexpected"),
            ("a = header:", "enter a header name"),
        ] {
            let error = format!("{:#}", parse(&format!("# x\n{rule}")).unwrap_err());
            assert!(error.starts_with("Capture line 2: "), "{error}");
            assert!(error.contains(message), "{rule}: {error}");
        }
    }
}
