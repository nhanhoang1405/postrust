//! Finds credentials typed directly into a request, which would otherwise be
//! saved in the workspace file that teammates share.
use crate::model::Request;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Field {
    Url,
    Params,
    Headers,
    Auth,
}
impl Field {
    pub fn text_mut(self, request: &mut Request) -> &mut String {
        match self {
            Field::Url => &mut request.url,
            Field::Params => &mut request.params,
            Field::Headers => &mut request.headers,
            Field::Auth => &mut request.bearer,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Literal {
    pub field: Field,
    pub range: Range<usize>,
    pub value: String,
    /// Where it was found, for people.
    pub place: String,
    /// A variable name that fits the value.
    pub variable: String,
}
/// Lists literal credentials in the order they appear within each field.
pub fn find(request: &Request) -> Vec<Literal> {
    let mut found = vec![];
    let mut add = |field, start: usize, value: &str, place: String, name: &str| {
        let offset = value.len() - value.trim_start().len();
        let value = value.trim();
        if !value.is_empty() && !value.contains("{{") {
            found.push(Literal {
                field,
                range: start + offset..start + offset + value.len(),
                value: value.to_string(),
                place,
                variable: variable_name(name),
            });
        }
    };
    let url = &request.url;
    let end = url.find('#').unwrap_or(url.len());
    let query = url[..end].find('?').unwrap_or(end);
    if let Some(scheme) = url[..query].find("://") {
        let start = scheme + 3;
        let stop = url[start..query].find('/').map_or(query, |i| start + i);
        if let Some(at) = url[start..stop].rfind('@')
            && let Some(colon) = url[start..start + at].find(':')
        {
            let password = start + colon + 1;
            add(
                Field::Url,
                password,
                &url[password..start + at],
                "URL password".into(),
                "password",
            );
        }
    }
    if query < end {
        let mut start = query + 1;
        for pair in url[start..end].split('&') {
            if let Some((key, value)) = pair.split_once('=')
                && sensitive(key)
            {
                let at = start + key.len() + 1;
                add(Field::Url, at, value, format!("URL parameter {key}"), key);
            }
            start += pair.len() + 1;
        }
    }
    for (start, line) in lines(&request.params) {
        if let Some((key, value)) = line.split_once('=')
            && sensitive(key)
        {
            let at = start + key.len() + 1;
            let key = key.trim();
            add(Field::Params, at, value, format!("Parameter {key}"), key);
        }
    }
    for (start, line) in lines(&request.headers) {
        if let Some((key, value)) = line.split_once(':')
            && sensitive(key)
        {
            let mut at = start + key.len() + 1;
            let mut value = value;
            let key = key.trim();
            let mut name = key;
            // Keep the scheme readable: only the part after "Bearer " is secret.
            let trimmed = value.trim_start();
            if key.to_ascii_lowercase().ends_with("authorization")
                && let Some((scheme, rest)) = trimmed.split_once(' ')
                && scheme
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            {
                at += value.len() - rest.len();
                value = rest;
                name = if scheme.eq_ignore_ascii_case("basic") {
                    "basic_credentials"
                } else {
                    "token"
                };
            }
            add(Field::Headers, at, value, format!("Header {key}"), name);
        }
    }
    add(
        Field::Auth,
        0,
        &request.bearer,
        "Auth token".into(),
        "token",
    );
    found
}
/// Byte offset and text of each line that is not blank or a comment.
fn lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut start = 0;
    text.split('\n')
        .map(move |line| {
            let at = start;
            start += line.len() + 1;
            (at, line)
        })
        .filter(|(_, line)| !line.trim().is_empty() && !line.trim_start().starts_with('#'))
}
fn sensitive(name: &str) -> bool {
    let name: String = name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase();
    // Pagination and model limits only look like credentials.
    if ["pagetoken", "nexttoken", "maxtokens", "continuationtoken"]
        .iter()
        .any(|harmless| name.contains(harmless))
    {
        return false;
    }
    ["auth", "key", "sig", "signature"].contains(&name.as_str())
        || [
            "authorization",
            "cookie",
            "token",
            "secret",
            "password",
            "passwd",
            "credential",
            "apikey",
            "accesskey",
            "privatekey",
            "sessionid",
        ]
        .iter()
        .any(|word| name.contains(word))
}
/// Turns a header or parameter name into a variable name, such as `x_api_key`.
pub fn variable_name(name: &str) -> String {
    let name: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    match name.trim_matches('_') {
        "" => "secret".into(),
        name if name.starts_with(|c: char| c.is_ascii_digit()) => format!("_{name}"),
        name => name.into(),
    }
}
/// Replaces literals in a request. `name` gives the variable for each one.
pub fn replace(request: &mut Request, literals: &[Literal], name: impl Fn(&Literal) -> String) {
    // Later ranges first, so that earlier ones stay valid.
    for literal in literals.iter().rev() {
        let text = literal.field.text_mut(request);
        text.replace_range(literal.range.clone(), &format!("{{{{{}}}}}", name(literal)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request() -> Request {
        Request {
            url: "https://user:pa%40ss@host.example/a?page=2&api_key=K1&next_page_token=x#token=no"
                .into(),
            params: "# token=comment\nlimit=10\naccess_token = P1 \nq={{token}}".into(),
            headers:
                "accept: */*\nAuthorization:  Bearer H1\nX-Api-Key: 世界\nCookie: {{cookie}}\nCookie: a=b; c=d"
                    .into(),
            bearer: " B1 ".into(),
            ..Request::default()
        }
    }
    #[test]
    fn finds_literal_credentials_but_not_variables_or_ordinary_values() {
        let found = find(&request());
        let summary: Vec<_> = found
            .iter()
            .map(|l| (l.place.as_str(), l.value.as_str(), l.variable.as_str()))
            .collect();
        assert_eq!(
            summary,
            [
                ("URL password", "pa%40ss", "password"),
                ("URL parameter api_key", "K1", "api_key"),
                ("Parameter access_token", "P1", "access_token"),
                ("Header Authorization", "H1", "token"),
                ("Header X-Api-Key", "世界", "x_api_key"),
                ("Header Cookie", "a=b; c=d", "cookie"),
                ("Auth token", "B1", "token"),
            ]
        );
        for clean in [
            Request::default(),
            Request {
                url: "{{base_url}}/users?x=1".into(),
                bearer: "{{token}}".into(),
                ..Request::default()
            },
        ] {
            assert!(find(&clean).is_empty());
        }
    }
    #[test]
    fn replacing_keeps_everything_around_the_secret() {
        let mut request = request();
        let found = find(&request);
        replace(&mut request, &found, |l| l.variable.clone());
        assert_eq!(
            request.url,
            "https://user:{{password}}@host.example/a?page=2&api_key={{api_key}}&next_page_token=x#token=no"
        );
        assert_eq!(
            request.params,
            "# token=comment\nlimit=10\naccess_token = {{access_token}} \nq={{token}}"
        );
        assert_eq!(
            request.headers,
            "accept: */*\nAuthorization:  Bearer {{token}}\nX-Api-Key: {{x_api_key}}\nCookie: {{cookie}}\nCookie: {{cookie}}"
        );
        assert_eq!(request.bearer, " {{token}} ");
        assert!(find(&request).is_empty());
    }
    #[test]
    fn variable_names_are_usable_everywhere() {
        assert_eq!(variable_name(" X-Api-Key "), "x_api_key");
        assert_eq!(variable_name("2fa"), "_2fa");
        assert_eq!(variable_name("--"), "secret");
    }
}
