//! Re-indents JSON text without parsing its values, so numbers, key order and
//! duplicate keys are displayed exactly as the server sent them.

const MAX_DEPTH: usize = 128;
const MAX_OUTPUT: usize = 16 * 1024 * 1024;

/// Formats a complete JSON document. Returns `None` for anything else, and for
/// documents nested or expanded so far that indentation would exhaust memory.
pub fn pretty(text: &str) -> Option<String> {
    serde_json::from_str::<serde::de::IgnoredAny>(text).ok()?;
    indent(text)
}
/// Formats the start of a JSON document whose end was cut off.
pub fn pretty_prefix(text: &str) -> Option<String> {
    text.trim_start()
        .starts_with(['{', '['])
        .then(|| indent(text))
        .flatten()
}
fn indent(text: &str) -> Option<String> {
    let mut output = String::with_capacity(text.len() + text.len() / 2);
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut chars = text.chars().peekable();
    let new_line = |output: &mut String, depth: usize| {
        output.push('\n');
        output.extend(std::iter::repeat_n("  ", depth));
    };
    while let Some(ch) = chars.next() {
        if in_string {
            output.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => {
                in_string = true;
                output.push(ch);
            }
            '{' | '[' => {
                output.push(ch);
                while chars.next_if(|c| c.is_ascii_whitespace()).is_some() {}
                if let Some(end) = chars.next_if(|c| matches!(c, '}' | ']')) {
                    output.push(end);
                } else {
                    depth += 1;
                    if depth > MAX_DEPTH {
                        return None;
                    }
                    new_line(&mut output, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                new_line(&mut output, depth);
                output.push(ch);
            }
            ',' => {
                output.push(ch);
                new_line(&mut output, depth);
            }
            ':' => output.push_str(": "),
            _ if ch.is_ascii_whitespace() => {}
            _ => output.push(ch),
        }
        if output.len() > MAX_OUTPUT {
            return None;
        }
    }
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_order_numbers_duplicates_and_string_contents() {
        let source = r#"{"zeta":1,"alpha":12345678901234567890123,"price":1.10,"dup":1,"dup":2,"text":"a, {b}: \"c\" [世界]\\","empty":{},"list":[ ],"nested":[1,{"x":null}]}"#;
        assert_eq!(
            pretty(source).unwrap(),
            r#"{
  "zeta": 1,
  "alpha": 12345678901234567890123,
  "price": 1.10,
  "dup": 1,
  "dup": 2,
  "text": "a, {b}: \"c\" [世界]\\",
  "empty": {},
  "list": [],
  "nested": [
    1,
    {
      "x": null
    }
  ]
}"#
        );
    }
    #[test]
    fn reformatting_is_stable_and_scalars_are_unchanged() {
        let once = pretty("[1, {\"a\": [true]}]").unwrap();
        assert_eq!(pretty(&once).unwrap(), once);
        assert_eq!(pretty(" 1.50 ").unwrap(), "1.50");
        assert!(pretty("plain text").is_none());
        assert!(pretty("{\"a\":1").is_none());
    }
    #[test]
    fn formats_truncated_documents_but_not_other_text() {
        assert_eq!(
            pretty_prefix("{\"a\":[1,2").unwrap(),
            "{\n  \"a\": [\n    1,\n    2"
        );
        assert!(pretty_prefix("<html>").is_none());
    }
    #[test]
    fn hostile_nesting_and_expansion_are_shown_unformatted() {
        let deep = "[".repeat(500_000) + &"]".repeat(500_000);
        assert!(pretty(&deep).is_none());
        let wide = "[".repeat(120) + &"0,".repeat(500_000) + "0" + &"]".repeat(120);
        assert!(pretty(&wide).is_none());
    }
}
