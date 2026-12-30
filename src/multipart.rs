//! Form uploads: the body holds one `name=value` or `name=@path` per line.
use crate::{files, variables::Lookup};
use anyhow::{Context, Result, bail};
use reqwest::multipart::{Form, Part};
use std::{fs::File, path::Path};

#[derive(Debug, PartialEq)]
pub struct Field<'a> {
    pub name: &'a str,
    pub content: Content<'a>,
}
#[derive(Debug, PartialEq)]
pub enum Content<'a> {
    Text(&'a str),
    File {
        path: String,
        kind: Option<&'a str>,
        filename: Option<&'a str>,
    },
}
/// Whether a content type asks for a form. A type with its own boundary comes with a
/// body that is already encoded, which is sent as it is.
pub fn is_form(content_type: &str) -> bool {
    let (kind, options) = content_type.split_once(';').unwrap_or((content_type, ""));
    kind.trim().eq_ignore_ascii_case("multipart/form-data")
        && !options.to_ascii_lowercase().contains("boundary")
}
/// The same for the text of the Headers tab.
pub fn is_form_request(headers: &str) -> bool {
    headers
        .lines()
        .filter_map(|line| line.split_once(':'))
        .any(|(name, value)| name.trim().eq_ignore_ascii_case("content-type") && is_form(value))
}
/// Reads the lines before variables are replaced, so that the value of a variable
/// can add neither fields nor files.
pub fn parse(body: &str) -> Result<Vec<Field<'_>>> {
    body.lines()
        .enumerate()
        .map(|(index, line)| (index + 1, line.trim_start()))
        .filter(|(_, line)| !line.trim_end().is_empty() && !line.starts_with('#'))
        .map(|(number, line)| field(line).with_context(|| format!("Form line {number}")))
        .collect()
}
fn field(line: &str) -> Result<Field<'_>> {
    let (name, value) = line
        .split_once('=')
        .context("use name=value or name=@path")?;
    let name = name.trim();
    if name.is_empty() {
        bail!("enter a field name before =");
    }
    let content = if let Some(file) = value.trim_start().strip_prefix('@') {
        let (path, mut options) = file_path(file)?;
        if path.is_empty() {
            bail!("enter a file path after @");
        }
        let (mut kind, mut filename) = (None, None);
        while !options.is_empty() {
            let option;
            (option, options) = options.split_once(';').unwrap_or((options, ""));
            match option.split_once('=').map(|(k, v)| (k.trim(), v.trim())) {
                Some(("type", value)) => kind = Some(value),
                Some(("filename", value)) => filename = Some(value),
                _ if option.trim().is_empty() => {}
                _ => bail!("unknown file option {:?}", option.trim()),
            }
        }
        Content::File {
            path,
            kind,
            filename,
        }
    } else {
        // `\@` starts a value with a plain @.
        Content::Text(if value.starts_with("\\@") {
            &value[1..]
        } else {
            value
        })
    };
    Ok(Field { name, content })
}
/// Splits a path, which can be quoted, from the options that follow it.
fn file_path(text: &str) -> Result<(String, &str)> {
    let Some(quoted) = text.strip_prefix('"') else {
        let (path, options) = text.split_once(';').unwrap_or((text, ""));
        return Ok((path.trim().into(), options));
    };
    let mut path = String::new();
    let mut chars = quoted.char_indices();
    while let Some((index, ch)) = chars.next() {
        match ch {
            '"' => return Ok((path, &quoted[index + 1..])),
            '\\' => path.extend(chars.next().map(|(_, ch)| ch)),
            ch => path.push(ch),
        }
    }
    bail!("unclosed quote in file path")
}
/// The type sent with a file when none is given.
pub fn guess_type(path: &Path) -> String {
    mime_guess::from_path(path)
        .first_or_octet_stream()
        .essence_str()
        .into()
}
/// Builds the form. Relative paths start at `folder`. Also tells whether files are sent.
pub fn form(body: &str, lookup: &Lookup, folder: &Path) -> Result<(Form, bool)> {
    let mut form = Form::new().percent_encode_noop();
    let mut has_files = false;
    for field in parse(body)? {
        // Names are written as browsers do, since they are inside quotes.
        let name = lookup
            .resolve(field.name)?
            .replace('"', "%22")
            .replace('\r', "%0D")
            .replace('\n', "%0A");
        let part = match field.content {
            Content::Text(text) => Part::text(lookup.resolve(text)?),
            Content::File {
                path,
                kind,
                filename,
            } => {
                has_files = true;
                let path = files::expand(&lookup.resolve(&path)?, folder)?;
                let shown = files::shorten(&path);
                // Checked first: opening a pipe would wait for its other end.
                let metadata =
                    std::fs::metadata(&path).with_context(|| format!("Cannot read {shown}"))?;
                if !metadata.is_file() {
                    bail!("{shown} is not a file");
                }
                let file = File::open(&path).with_context(|| format!("Cannot read {shown}"))?;
                let filename = match filename {
                    Some(filename) => lookup.resolve(filename)?,
                    None => path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                };
                if filename.contains(char::is_control) {
                    bail!("the name of {shown:?} contains control characters");
                }
                let kind = match kind {
                    Some(kind) => lookup.resolve(kind)?,
                    None => guess_type(&path),
                };
                Part::stream_with_length(tokio::fs::File::from_std(file), metadata.len())
                    .file_name(filename)
                    .mime_str(&kind)
                    .with_context(|| format!("invalid type {kind:?}"))?
            }
        };
        form = form.part(name, part);
    }
    Ok((form, has_files))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_plain_form_types_are_encoded() {
        assert!(is_form("multipart/form-data"));
        assert!(is_form(" Multipart/Form-Data ; charset=utf-8"));
        assert!(!is_form("multipart/form-data; Boundary=x"));
        assert!(!is_form("multipart/mixed"));
        assert!(is_form_request("a: b\ncontent-type: multipart/form-data"));
        assert!(!is_form_request("# Content-Type: multipart/form-data"));
    }
    #[test]
    fn lines_describe_text_and_files() {
        let fields = parse(
            "# note\n\nname=a=b \n note = \nhandle=\\@me\nfile = @ a b.txt ; type=text/x; filename=c.txt\nq=@\"a;\\\"b\\\".txt\";type=image/png",
        )
        .unwrap();
        let text = |name, text| Field {
            name,
            content: Content::Text(text),
        };
        let file = |name, path: &str, kind, filename| Field {
            name,
            content: Content::File {
                path: path.into(),
                kind: Some(kind),
                filename,
            },
        };
        assert_eq!(
            fields,
            [
                text("name", "a=b "),
                text("note", " "),
                text("handle", "@me"),
                file("file", "a b.txt", "text/x", Some("c.txt")),
                file("q", "a;\"b\".txt", "image/png", None),
            ]
        );
        for (line, message) in [
            ("name", "use name=value"),
            ("=x", "field name"),
            ("f=@", "file path"),
            ("f=@\"x", "unclosed quote"),
            ("f=@x;size=1", "unknown file option"),
        ] {
            let error = format!("{:#}", parse(line).unwrap_err());
            assert!(error.starts_with("Form line 1: "), "{error}");
            assert!(error.contains(message), "{line}: {error}");
        }
    }
    #[test]
    fn variables_cannot_add_files_or_fields() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("secret"), "S").unwrap();
        let lookup = Lookup::of(&[("x", "@secret\nevil=@secret")]);
        let (_, files) = form("a={{x}}", &lookup, folder.path()).unwrap();
        assert!(!files);
        let (_, files) = form("a=@secret", &lookup, folder.path()).unwrap();
        assert!(files);
        for body in ["a=@missing", "a=@.", "a=@secret;type=x", "a={{unset}}"] {
            assert!(form(body, &lookup, folder.path()).is_err(), "{body}");
        }
    }
}
