//! Reads and writes curl commands.
use crate::{
    files,
    model::{METHODS, Request},
    multipart::{self, Content},
    secrets,
    variables::{self, Lookup, Part},
};
use anyhow::{Context, Result, bail};
use base64::{Engine, prelude::BASE64_STANDARD};
use std::{iter::Peekable, path::Path, str::Chars};

#[derive(Debug, PartialEq)]
pub struct Imported {
    pub request: Request,
    /// Parts of the command that the request does not reproduce.
    pub skipped: Vec<String>,
}
pub fn is_command(text: &str) -> bool {
    let text = text.trim_start();
    let text = text.strip_prefix("$ ").unwrap_or(text).trim_start();
    text.strip_prefix("curl")
        .is_some_and(|rest| rest.starts_with(|c: char| c.is_whitespace() || c == '\\'))
}
/// Options that only affect curl's own output, or that postrust always does.
const HARMLESS: [&str; 24] = [
    "-s",
    "--silent",
    "-S",
    "--show-error",
    "-v",
    "--verbose",
    "-i",
    "--include",
    "--show-headers",
    "-#",
    "--progress-bar",
    "--no-progress-meter",
    "-N",
    "--no-buffer",
    "-f",
    "--fail",
    "--fail-with-body",
    "-g",
    "--globoff",
    "-q",
    "--disable",
    "--compressed",
    "--http1.1",
    "--no-keepalive",
];
const SHORT_WITH_VALUE: &str = "AbcCdDeEFHKmoPQrtTuUwxXyYz";
/// Options that postrust does not support but whose value must be skipped with them.
const LONG_WITH_VALUE: [&str; 42] = [
    "--aws-sigv4",
    "--cacert",
    "--capath",
    "--cert",
    "--cert-type",
    "--ciphers",
    "--config",
    "--connect-timeout",
    "--connect-to",
    "--cookie-jar",
    "--dns-servers",
    "--doh-url",
    "--dump-header",
    "--expect100-timeout",
    "--interface",
    "--keepalive-time",
    "--key",
    "--key-type",
    "--limit-rate",
    "--local-port",
    "--max-filesize",
    "--max-redirs",
    "--max-time",
    "--netrc-file",
    "--noproxy",
    "--output",
    "--output-dir",
    "--pass",
    "--pinnedpubkey",
    "--proto",
    "--proxy",
    "--proxy-header",
    "--proxy-user",
    "--range",
    "--request-target",
    "--resolve",
    "--retry",
    "--retry-delay",
    "--retry-max-time",
    "--tls-max",
    "--unix-socket",
    "--write-out",
];
pub fn import(text: &str) -> Result<Imported> {
    let (words, mut skipped) = words(text)?;
    let mut words = words.into_iter().skip_while(|word| word == "$");
    words.next().context("Enter a curl command")?;
    let mut request = Request {
        headers: String::new(),
        url: String::new(),
        ..Request::default()
    };
    let mut method = None;
    let mut headers: Vec<(String, String)> = vec![];
    let mut removed: Vec<String> = vec![];
    let mut data: Vec<String> = vec![];
    let mut form: Vec<String> = vec![];
    let mut user = None;
    let (mut has_data, mut json, mut get, mut head) = (false, false, false, false);
    let mut plain = false;
    let mut pending: Vec<String> = vec![];
    // `-sSXPOST` is `-s -S -X POST`; split off one option at a time.
    while let Some(word) = pending.pop().or_else(|| words.next()) {
        if plain || !word.starts_with('-') || word == "-" {
            if request.url.is_empty() {
                request.url = word;
            } else {
                skipped.push(word);
            }
            continue;
        }
        if word == "--" {
            plain = true;
            continue;
        }
        let mut name = word.clone();
        let mut attached = None;
        if !word.starts_with("--") {
            let mut chars = word.chars().skip(1);
            let option = chars.next().unwrap_or_default();
            let rest: String = chars.collect();
            name = format!("-{option}");
            if !rest.is_empty() {
                if SHORT_WITH_VALUE.contains(option) {
                    attached = Some(rest);
                } else {
                    pending.push(format!("-{rest}"));
                }
            }
        }
        if HARMLESS.contains(&name.as_str()) {
            continue;
        }
        let mut value = || {
            attached
                .take()
                .or_else(|| words.next())
                .with_context(|| format!("{name} needs a value"))
        };
        match name.as_str() {
            "-X" | "--request" => method = Some(value()?.to_ascii_uppercase()),
            "--url" => request.url = value()?,
            "-G" | "--get" => get = true,
            "-I" | "--head" => head = true,
            "-A" | "--user-agent" => headers.push(("User-Agent".into(), value()?)),
            "-e" | "--referer" => headers.push(("Referer".into(), value()?)),
            "-u" | "--user" => user = Some(value()?),
            "--oauth2-bearer" => request.bearer = value()?,
            "-b" | "--cookie" => {
                let cookies = value()?;
                if cookies.contains('=') || cookies.contains("{{") {
                    headers.push(("Cookie".into(), cookies));
                } else {
                    skipped.push(format!("{name} {cookies} (cookie file)"));
                }
            }
            "-H" | "--header" => {
                let header = value()?.replace(['\r', '\n'], " ");
                if let Some((key, content)) = header.split_once(':') {
                    let (key, content) = (key.trim().to_string(), content.trim().to_string());
                    if content.is_empty() {
                        removed.push(key.to_ascii_lowercase());
                    } else {
                        headers.push((key, content));
                    }
                } else if let Some(key) = header.trim().strip_suffix(';') {
                    headers.push((key.into(), String::new()));
                } else {
                    skipped.push(format!("{name} {header}"));
                }
            }
            "-d" | "--data" | "--data-ascii" | "--data-binary" | "--data-raw" | "--json"
            | "--data-urlencode" => {
                has_data = true;
                json |= name == "--json";
                let content = value()?;
                let from_file = match name.as_str() {
                    "--data-raw" => false,
                    "--data-urlencode" => content
                        .find(['=', '@'])
                        .is_some_and(|i| content[i..].starts_with('@')),
                    _ => content.starts_with('@'),
                };
                if from_file {
                    skipped.push(format!("{name} {content} (file contents)"));
                } else if name == "--data-urlencode" {
                    data.push(match content.split_once('=') {
                        Some(("", text)) => encode(text),
                        Some((key, text)) => format!("{key}={}", encode(text)),
                        None => encode(&content),
                    });
                } else {
                    data.push(content);
                }
            }
            "-F" | "--form" | "--form-string" => match form_line(&name, &value()?) {
                Ok(line) => form.push(line),
                Err(reason) => skipped.push(format!("{name} {reason}")),
            },
            _ => {
                let takes_value = LONG_WITH_VALUE.contains(&name.as_str())
                    || name.len() == 2 && SHORT_WITH_VALUE.contains(&name[1..]);
                if takes_value {
                    let value = value()?;
                    skipped.push(format!("{name} {value}"));
                } else {
                    skipped.push(name.clone());
                }
            }
        }
    }
    if request.url.is_empty() {
        bail!("the command has no URL");
    }
    if !request.url.contains("://") && !request.url.starts_with("{{") {
        request.url = format!("http://{}", request.url);
    }
    if !form.is_empty() && has_data {
        bail!("-d and -F cannot be combined");
    }
    // `--json` pieces are concatenated; form pieces are joined like a query.
    let body = data.join(if json { "" } else { "&" });
    if get && !body.is_empty() {
        let separator = if request.url.contains('?') { '&' } else { '?' };
        request.url = format!("{}{separator}{body}", request.url);
    } else {
        request.body = body;
    }
    if !form.is_empty() {
        request.body = form.join("\n");
        headers.retain(|(key, _)| !key.eq_ignore_ascii_case("content-type"));
        headers.push(("Content-Type".into(), "multipart/form-data".into()));
    }
    let method = method.unwrap_or_else(|| {
        let method = match (head, has_data && !get || !form.is_empty()) {
            (true, _) => "HEAD",
            (_, true) => "POST",
            _ => "GET",
        };
        method.into()
    });
    if !METHODS.contains(&method.as_str()) {
        bail!("method {method} is not supported");
    }
    request.method = method;
    if let Some(user) = user {
        if user.contains("{{") {
            // Variables cannot be encoded yet, but work inside the URL.
            if let Some((scheme, rest)) = request.url.split_once("://") {
                request.url = format!("{scheme}://{user}@{rest}");
            } else {
                skipped.push("-u (add it in Headers)".into());
            }
        } else {
            if !user.contains(':') {
                skipped.push("-u without a password".into());
            }
            let credentials = if user.contains(':') { user } else { user + ":" };
            headers.push((
                "Authorization".into(),
                format!("Basic {}", BASE64_STANDARD.encode(credentials)),
            ));
        }
    }
    let has = |headers: &[(String, String)], name: &str| {
        headers
            .iter()
            .any(|(key, _)| key.eq_ignore_ascii_case(name))
            || removed.iter().any(|key| key == name)
    };
    if !has(&headers, "accept") {
        let accept = if json { "application/json" } else { "*/*" };
        headers.insert(0, ("accept".into(), accept.into()));
    }
    if has_data && !get && !has(&headers, "content-type") {
        let kind = if json {
            "application/json"
        } else {
            "application/x-www-form-urlencoded"
        };
        headers.push(("Content-Type".into(), kind.into()));
    }
    // The Auth tab masks the token on screen.
    let bearer = headers.iter().position(|(key, value)| {
        key.eq_ignore_ascii_case("authorization")
            && value
                .get(..7)
                .is_some_and(|scheme| scheme.eq_ignore_ascii_case("bearer "))
    });
    if let Some(index) = bearer
        && request.bearer.is_empty()
    {
        request.bearer = headers.remove(index).1[7..].trim().into();
    }
    request.headers = headers
        .iter()
        .map(|(key, value)| format!("{key}: {value}").trim_end().to_string())
        .collect::<Vec<_>>()
        .join("\n");
    request.name = name_for(&request.url);
    Ok(Imported { request, skipped })
}
/// Converts a form option to a line of the body, or explains why that is not possible.
fn form_line(option: &str, field: &str) -> Result<String, String> {
    let (name, value) = field
        .split_once('=')
        .ok_or_else(|| format!("{field} (without =)"))?;
    let line = if option == "--form-string" || !value.starts_with(['@', '<', '"']) {
        if option != "--form-string" && value.contains(";type=") {
            return Err(format!("{name} (text with a type)"));
        }
        let escape = if value.trim_start().starts_with(['@', '\\']) {
            "\\"
        } else {
            ""
        };
        format!("{name}={escape}{value}")
    } else if value.starts_with('@') && value != "@-" {
        format!("{name}={value}")
    } else {
        return Err(format!("{name} (only text and @files are supported)"));
    };
    if line.contains(['\n', '\r']) {
        return Err(format!("{name} (text with line breaks)"));
    }
    match multipart::parse(&line) {
        Ok(fields) if fields.len() == 1 => Ok(line),
        Ok(_) => Err(format!("{name} (name starts with #)")),
        Err(error) => Err(format!("{name} ({:#})", error.root_cause())),
    }
}
/// Names a request after its path, or its host when there is none.
fn name_for(url: &str) -> String {
    let url = url.split(['?', '#']).next().unwrap_or_default();
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let path = path.trim_matches('/');
    let name = if path.is_empty() {
        host.rsplit('@').next().unwrap_or(host)
    } else {
        path
    };
    name.chars().take(60).collect()
}
/// Splits the first command into words like a POSIX shell. Shell variables become
/// `{{variables}}`. Also returns what was left out.
fn words(text: &str) -> Result<(Vec<String>, Vec<String>)> {
    if text.contains("^\"") || text.contains("^\n") || text.contains("^\r") {
        bail!("this is the Windows cmd form; choose \"Copy as cURL (bash)\" instead");
    }
    let mut words = vec![];
    let mut skipped = vec![];
    let mut word: Option<Vec<u8>> = None;
    let mut chars = text.trim().chars().peekable();
    fn put(word: &mut Option<Vec<u8>>, ch: char) {
        let mut buffer = [0; 4];
        word.get_or_insert_default()
            .extend(ch.encode_utf8(&mut buffer).bytes());
    }
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.next() {
                Some('\n') => {}
                Some('\r') => {
                    chars.next_if_eq(&'\n');
                }
                Some(escaped) => put(&mut word, escaped),
                None => {}
            },
            '\'' => {
                word.get_or_insert_default();
                loop {
                    match chars.next().context("unclosed ' in the command")? {
                        '\'' => break,
                        ch => put(&mut word, ch),
                    }
                }
            }
            '"' => {
                word.get_or_insert_default();
                loop {
                    match chars.next().context("unclosed \" in the command")? {
                        '"' => break,
                        '\\' => match chars.next() {
                            Some('\n') => {}
                            Some(ch) if matches!(ch, '"' | '\\' | '$' | '`') => put(&mut word, ch),
                            Some(ch) => {
                                put(&mut word, '\\');
                                put(&mut word, ch);
                            }
                            None => {}
                        },
                        '$' => variable(&mut chars)?
                            .chars()
                            .for_each(|ch| put(&mut word, ch)),
                        '`' => bail!("command substitution is not supported"),
                        ch => put(&mut word, ch),
                    }
                }
            }
            '$' if chars.peek() == Some(&'\'') => {
                chars.next();
                ansi(&mut chars, word.get_or_insert_default())?;
            }
            '$' => variable(&mut chars)?
                .chars()
                .for_each(|ch| put(&mut word, ch)),
            '`' => bail!("command substitution is not supported"),
            ' ' | '\t' | '\r' => words.extend(word.take()),
            '\n' | '|' | '&' | ';' | '<' | '>' => {
                let rest: String = std::iter::once(ch).chain(chars.by_ref()).collect();
                if !rest.trim().is_empty() {
                    let mut shown: String = rest.trim().chars().take(20).collect();
                    if shown.len() < rest.trim().len() {
                        shown.push('…');
                    }
                    skipped.push(format!("{} (after the command)", shown.replace('\n', " ")));
                }
            }
            ch => put(&mut word, ch),
        }
    }
    words.extend(word);
    let words = words
        .into_iter()
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .collect();
    Ok((words, skipped))
}
fn variable(chars: &mut Peekable<Chars<'_>>) -> Result<String> {
    let braced = chars.next_if_eq(&'{').is_some();
    if !braced && chars.peek() == Some(&'(') {
        bail!("command substitution is not supported");
    }
    let mut name = String::new();
    while let Some(ch) = chars.next_if(|c| c.is_ascii_alphanumeric() || *c == '_') {
        name.push(ch);
    }
    if braced && chars.next() != Some('}') {
        bail!("only plain ${{name}} variables are supported");
    }
    Ok(if name.is_empty() {
        "$".into()
    } else {
        format!("{{{{{name}}}}}")
    })
}
/// The inside of `$'…'`, which browsers use for special characters.
fn ansi(chars: &mut Peekable<Chars<'_>>, word: &mut Vec<u8>) -> Result<()> {
    let mut buffer = [0; 4];
    let digits = |chars: &mut Peekable<Chars<'_>>, radix: u32, most: usize| {
        let mut number = None;
        for _ in 0..most {
            let Some(digit) = chars.peek().and_then(|c| c.to_digit(radix)) else {
                break;
            };
            chars.next();
            number = Some(number.unwrap_or(0) * radix + digit);
        }
        number
    };
    // JavaScript escapes characters outside the basic plane as two units.
    let mut high = None;
    loop {
        let ch = chars.next().context("unclosed ' in the command")?;
        if ch == '\'' {
            return Ok(());
        }
        if ch != '\\' {
            word.extend(ch.encode_utf8(&mut buffer).bytes());
            continue;
        }
        let escaped = chars.next().context("unclosed ' in the command")?;
        let plain = match escaped {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            'a' => '\x07',
            'b' => '\x08',
            'e' | 'E' => '\x1b',
            'f' => '\x0c',
            'v' => '\x0b',
            'x' => {
                word.push(digits(chars, 16, 2).context("incomplete \\x escape")? as u8);
                continue;
            }
            '0'..='7' => {
                let first = escaped.to_digit(8).unwrap_or(0);
                let mut value = first;
                for _ in 0..2 {
                    if let Some(digit) = digits(chars, 8, 1) {
                        value = value * 8 + digit;
                    }
                }
                word.push(value as u8);
                continue;
            }
            'u' | 'U' => {
                let most = if escaped == 'u' { 4 } else { 8 };
                let code = digits(chars, 16, most).context("incomplete \\u escape")?;
                match (high.take(), code) {
                    (_, 0xD800..=0xDBFF) => {
                        high = Some(code);
                        continue;
                    }
                    (Some(high), 0xDC00..=0xDFFF) => {
                        char::from_u32(0x10000 + ((high - 0xD800) << 10) + (code - 0xDC00))
                    }
                    _ => char::from_u32(code),
                }
                .unwrap_or(char::REPLACEMENT_CHARACTER)
            }
            other => other,
        };
        word.extend(plain.encode_utf8(&mut buffer).bytes());
    }
}
/// Percent-encodes text but leaves `{{variables}}` alone.
fn encode(text: &str) -> String {
    let encode = |text: &str| {
        text.bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                    char::from(b).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect::<String>()
    };
    match variables::parts(text) {
        Ok(parts) => parts
            .iter()
            .map(|part| match part {
                Part::Text(text) => encode(text),
                Part::Variable(name) => format!("{{{{{name}}}}}"),
            })
            .collect(),
        Err(_) => encode(text),
    }
}

/// Text that is known, or a shell variable that the reader has to set.
#[derive(Clone, Debug)]
enum Piece {
    Text(String),
    Shell(String),
}
/// Writes a request as a command for a POSIX shell. Without `reveal`, private
/// values and typed credentials become shell variables. Relative paths of uploaded
/// files start at `folder`.
pub fn export(request: &Request, lookup: &Lookup, reveal: bool, folder: &Path) -> Result<String> {
    let mut request = request.clone();
    let mut hidden: Vec<(String, String)> = vec![];
    if !reveal {
        let literals = secrets::find(&request);
        for literal in &literals {
            if !hidden.iter().any(|(value, _)| *value == literal.value) {
                let base = &literal.variable;
                let name = std::iter::once(base.clone())
                    .chain((2..).map(|n| format!("{base}_{n}")))
                    .find(|name| {
                        lookup.get(name).is_none() && !hidden.iter().any(|(_, used)| used == name)
                    })
                    .unwrap_or_else(|| base.clone());
                hidden.push((literal.value.clone(), name));
            }
        }
        secrets::replace(&mut request, &literals, |literal| {
            hidden
                .iter()
                .find(|(value, _)| *value == literal.value)
                .map(|(_, name)| name.clone())
                .unwrap_or_default()
        });
    }
    let pieces = |template: &str| -> Result<Vec<Piece>> {
        variables::parts(template)?
            .into_iter()
            .map(|part| {
                Ok(match part {
                    Part::Text(text) => Piece::Text(text.into()),
                    Part::Variable(name) if reveal => Piece::Text(lookup.require(name)?.value),
                    Part::Variable(name) => match lookup.get(name) {
                        Some(found) if !found.private => Piece::Text(found.value),
                        _ => Piece::Shell(shell_name(name)),
                    },
                })
            })
            .collect()
    };
    let headers = lines(&request.headers)
        .map(|line| {
            let (name, value) = line
                .split_once(':')
                .context("Headers use one Name: value per line")?;
            Ok((pieces(name.trim())?, pieces(value.trim())?))
        })
        .collect::<Result<Vec<_>>>()?;
    let named = |header: &[Piece], name: &str| known(header).eq_ignore_ascii_case(name);
    let has = |name: &str| headers.iter().any(|(key, _)| named(key, name));
    let bearer = pieces(request.bearer.trim())?;
    let url = export_url(
        &pieces(&request.url)?,
        &request.params,
        !bearer.is_empty() || has("authorization"),
        &pieces,
    )?;
    let mut arguments = vec!["curl".to_string()];
    let body = pieces(&request.body)?;
    let is_form = multipart::is_form_request(&request.headers) && !body.is_empty();
    match (request.method.as_str(), body.is_empty()) {
        ("GET", true) | ("POST", false) => {}
        ("HEAD", true) => arguments.push("--head".into()),
        (method, _) => arguments.push(format!("-X {method}")),
    }
    if matches!(&url[..], pieces if pieces.iter().any(|p| matches!(p, Piece::Text(t) if t.contains(['[', ']', '{', '}']))))
    {
        arguments.push("--globoff".into());
    }
    arguments.push(quote(&url));
    for (name, value) in &headers {
        if !bearer.is_empty() && named(name, "authorization")
            // curl adds the type together with the boundary.
            || is_form && named(name, "content-type")
        {
            continue;
        }
        let mut header = name.clone();
        header.push(Piece::Text(
            if value.is_empty() { ";" } else { ": " }.into(),
        ));
        header.extend(value.iter().cloned());
        arguments.push(format!("-H {}", quote(&header)));
    }
    if !bearer.is_empty() {
        let mut header = vec![Piece::Text("Authorization: Bearer ".into())];
        header.extend(bearer);
        arguments.push(format!("-H {}", quote(&header)));
    }
    if is_form {
        for field in multipart::parse(&request.body)? {
            let mut argument = pieces(field.name)?;
            match field.content {
                Content::Text(text) => {
                    argument.push(Piece::Text("=".into()));
                    argument.extend(pieces(text)?);
                    arguments.push(format!("--form-string {}", quote(&argument)));
                }
                Content::File {
                    path,
                    kind,
                    filename,
                } => {
                    argument.push(Piece::Text("=@\"".into()));
                    argument.extend(export_path(pieces(&path)?, folder)?);
                    argument.push(Piece::Text("\";type=".into()));
                    argument.extend(match kind {
                        Some(kind) => pieces(kind)?,
                        None => vec![Piece::Text(multipart::guess_type(Path::new(&path)))],
                    });
                    if let Some(filename) = filename {
                        argument.push(Piece::Text(";filename=".into()));
                        argument.extend(pieces(filename)?);
                    }
                    arguments.push(format!("-F {}", quote(&argument)));
                }
            }
        }
    } else if !body.is_empty() {
        if !has("content-type") {
            // Keeps curl from adding its form type.
            arguments.push("-H 'Content-Type:'".into());
        }
        arguments.push(format!("--data-raw {}", quote(&body)));
    }
    let first = arguments
        .iter()
        .position(|argument| argument.starts_with(['\'', '"']))
        .unwrap_or(0);
    Ok(format!(
        "{}{}",
        arguments[..=first].join(" "),
        arguments[first + 1..]
            .iter()
            .map(|argument| format!(" \\\n  {argument}"))
            .collect::<String>()
    ))
}
/// A path for use inside double quotes. It is absolute when all of it is known.
fn export_path(path: Vec<Piece>, folder: &Path) -> Result<Vec<Piece>> {
    let path = if path.iter().all(|piece| matches!(piece, Piece::Text(_))) {
        let path = files::expand(&known(&path), folder)?;
        vec![Piece::Text(path.to_string_lossy().into_owned())]
    } else {
        path
    };
    Ok(path
        .into_iter()
        .map(|piece| match piece {
            Piece::Text(text) => Piece::Text(text.replace('\\', "\\\\").replace('"', "\\\"")),
            shell => shell,
        })
        .collect())
}
fn export_url(
    template: &[Piece],
    params: &str,
    authorized: bool,
    pieces: &impl Fn(&str) -> Result<Vec<Piece>>,
) -> Result<Vec<Piece>> {
    let mut url: Vec<Piece> = vec![];
    for piece in template {
        // The fragment is never sent.
        if let Piece::Text(text) = piece
            && let Some(end) = text.find('#')
        {
            url.push(Piece::Text(text[..end].into()));
            break;
        }
        url.push(piece.clone());
    }
    let mut query = url
        .iter()
        .any(|piece| matches!(piece, Piece::Text(text) if text.contains('?')));
    for line in lines(params) {
        let (key, value) = line
            .split_once('=')
            .context("Query parameters use one key=value per line")?;
        url.push(Piece::Text(if query { "&" } else { "?" }.into()));
        query = true;
        let encoded = |template: &str| -> Result<Vec<Piece>> {
            Ok(pieces(template)?
                .into_iter()
                .map(|piece| match piece {
                    Piece::Text(text) => Piece::Text(form_encode(&text)),
                    shell => shell,
                })
                .collect())
        };
        url.extend(encoded(key.trim())?);
        url.push(Piece::Text("=".into()));
        url.extend(encoded(value)?);
    }
    if url.iter().any(|piece| matches!(piece, Piece::Shell(_))) {
        return Ok(url);
    }
    // Without unknown parts, write exactly the URL that postrust would request.
    let mut url =
        reqwest::Url::parse(known(&url).trim()).context("Enter an absolute HTTP(S) URL")?;
    if authorized {
        let _ = url.set_username("");
        let _ = url.set_password(None);
    }
    Ok(vec![Piece::Text(url.into())])
}
/// Encodes a query value the way requests are sent, with `+` for spaces.
fn form_encode(text: &str) -> String {
    let mut url = reqwest::Url::parse("http://x").expect("a constant URL");
    url.query_pairs_mut().append_key_only(text);
    url.query().unwrap_or_default().into()
}
/// The text of all known pieces.
fn known(pieces: &[Piece]) -> String {
    pieces
        .iter()
        .filter_map(|piece| match piece {
            Piece::Text(text) => Some(text.as_str()),
            Piece::Shell(_) => None,
        })
        .collect()
}
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
}
fn shell_name(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    if name.starts_with(|c: char| c.is_ascii_digit()) {
        format!("_{name}")
    } else {
        name
    }
}
fn quote(pieces: &[Piece]) -> String {
    let mut output = String::new();
    let mut text = String::new();
    let flush = |text: &mut String, output: &mut String| {
        if !text.is_empty() {
            output.push_str(&format!("'{}'", text.replace('\'', "'\\''")));
            text.clear();
        }
    };
    for piece in pieces {
        match piece {
            Piece::Text(part) => text.push_str(part),
            Piece::Shell(name) => {
                flush(&mut text, &mut output);
                output.push_str(&format!("\"${name}\""));
            }
        }
    }
    flush(&mut text, &mut output);
    if output.is_empty() {
        output.push_str("''");
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    fn export(request: &Request, lookup: &Lookup, reveal: bool) -> Result<String> {
        super::export(request, lookup, reveal, Path::new("/work"))
    }
    fn imported(command: &str) -> Request {
        let imported = import(command).unwrap();
        assert_eq!(imported.skipped, [""; 0], "{command}");
        imported.request
    }
    #[test]
    fn recognises_commands_without_mistaking_addresses() {
        for yes in ["curl x", " $ curl 'x'", "curl \\\n x", "curl\tx"] {
            assert!(is_command(yes), "{yes}");
        }
        for no in ["curl.example/a", "https://curl x", "curly x", "", "curl"] {
            assert!(!is_command(no), "{no}");
        }
    }
    #[test]
    fn imports_a_command_copied_from_a_browser() {
        let request = imported(
            "curl 'https://api.example/users?page=1' \\\n  -H 'accept: application/json' \\\n  -H 'authorization: Bearer abc' \\\n  -H 'content-type: application/json' \\\r\n  -b 'a=1; b=2' \\\n  --data-raw $'{\"name\":\"O\\'Neil\\u0021 \\ud83c\\udf0d\\n\"}' \\\n  --compressed",
        );
        assert_eq!(request.method, "POST");
        assert_eq!(request.url, "https://api.example/users?page=1");
        assert_eq!(request.name, "users");
        assert_eq!(request.bearer, "abc");
        assert_eq!(
            request.headers,
            "accept: application/json\ncontent-type: application/json\nCookie: a=1; b=2"
        );
        assert_eq!(request.body, "{\"name\":\"O'Neil! 🌍\n\"}");
    }
    #[test]
    fn imports_short_joined_and_repeated_options() {
        let request = imported("curl -sSXPUT -Hx:1 -da=1 -d 'b= 2' localhost:8000/x");
        assert_eq!(request.method, "PUT");
        assert_eq!(request.url, "http://localhost:8000/x");
        assert_eq!(request.body, "a=1&b= 2");
        assert_eq!(
            request.headers,
            "accept: */*\nx: 1\nContent-Type: application/x-www-form-urlencoded"
        );
        let request = imported("curl -G --data-urlencode 'q=a b&世' -d c=1 http://x/s?z=0");
        assert_eq!(request.method, "GET");
        assert_eq!(request.url, "http://x/s?z=0&q=a%20b%26%E4%B8%96&c=1");
        assert!(request.body.is_empty() && !request.headers.contains("Content-Type"));
        let request = imported("curl --json '{\"a\":' --json '1}' -u me:pw https://x");
        assert_eq!(request.body, "{\"a\":1}");
        assert_eq!(
            request.headers,
            "accept: application/json\nAuthorization: Basic bWU6cHc=\nContent-Type: application/json"
        );
        assert_eq!(imported("curl -I https://u:p@host").method, "HEAD");
        assert_eq!(imported("curl -I https://u:p@host").name, "host");
    }
    #[test]
    fn shell_variables_become_workspace_variables() {
        let request = imported(
            "curl \"$BASE/users/${ID}\" -H \"Authorization: Bearer \"\"$token\" -H 'X: $literal' -d \"\\$5\"",
        );
        assert_eq!(request.url, "{{BASE}}/users/{{ID}}");
        assert_eq!(request.bearer, "{{token}}");
        assert!(request.headers.contains("X: $literal"));
        assert_eq!(request.body, "$5");
        // Credentials that are not known yet go into the URL when it has a scheme.
        let request = imported("curl -u \"$user:$pass\" https://x/a");
        assert_eq!(request.url, "https://{{user}}:{{pass}}@x/a");
        let imported = import("curl -u \"$user:$pass\" \"$BASE/a\"").unwrap();
        assert_eq!(imported.skipped, ["-u (add it in Headers)"]);
    }
    #[test]
    fn everything_left_out_is_reported() {
        let imported = import(
            "curl -kL -o out.txt --max-time 5 --cert c.pem -d @body.json --new-option https://x/a https://y | jq .",
        )
        .unwrap();
        assert_eq!(imported.request.url, "https://x/a");
        assert_eq!(
            imported.skipped,
            [
                "| jq . (after the command)",
                "-k",
                "-L",
                "-o out.txt",
                "--max-time 5",
                "--cert c.pem",
                "-d @body.json (file contents)",
                "--new-option",
                "https://y",
            ]
        );
    }
    #[test]
    fn unusable_commands_are_refused() {
        for (command, message) in [
            ("curl", "no URL"),
            ("curl 'https://x", "unclosed '"),
            ("curl \"https://x", "unclosed \""),
            ("curl https://x -H", "-H needs a value"),
            ("curl -X PROPFIND https://x", "PROPFIND is not supported"),
            ("curl https://x/$(id)", "command substitution"),
            ("curl \"https://x/`id`\"", "command substitution"),
            ("curl ^\"https://x^\"", "Windows cmd"),
        ] {
            let error = import(command).unwrap_err().to_string();
            assert!(error.contains(message), "{command}: {error}");
        }
    }
    fn lookup() -> Lookup {
        let mut lookup = Lookup::of(&[("base_url", "http://localhost:8000"), ("page", "1")]);
        lookup.layers.insert(
            0,
            crate::variables::Layer {
                values: [
                    ("token".to_string(), "S3CRET it's".to_string()),
                    ("api-key".to_string(), "S3CRET2".to_string()),
                ]
                .into(),
                private: true,
            },
        );
        lookup
    }
    fn request() -> Request {
        Request {
            method: "POST".into(),
            url: "{{base_url}}/a b?x=[1]#part".into(),
            params: "q=ä &{{page}}\n# note\nkey={{api-key}}".into(),
            headers: "X-Quote: it's\nX-Empty:\nX-{{page}}: 2\nCookie: sid=S3CRET3".into(),
            body: "{\"t\":\"{{token}}\"}\nline 2".into(),
            bearer: "{{token}}".into(),
            ..Request::default()
        }
    }
    #[test]
    fn exports_without_private_values_or_typed_credentials() {
        let command = export(&request(), &lookup(), false).unwrap();
        assert!(!command.contains("S3CRET"), "{command}");
        assert_eq!(
            command,
            r#"curl --globoff 'http://localhost:8000/a b?x=[1]&q=%C3%A4+%261&key='"$api_key" \
  -H 'X-Quote: it'\''s' \
  -H 'X-Empty;' \
  -H 'X-1: 2' \
  -H 'Cookie: '"$cookie" \
  -H 'Authorization: Bearer '"$token" \
  -H 'Content-Type:' \
  --data-raw '{"t":"'"$token"'"}
line 2'"#
        );
        // Importing it again gives the variables back.
        let back = import(&command).unwrap();
        assert_eq!(back.skipped, [""; 0]);
        assert_eq!(back.request.bearer, "{{token}}");
        assert_eq!(back.request.body, request().body);
    }
    #[test]
    fn exports_complete_commands_when_asked() {
        let command = export(&request(), &lookup(), true).unwrap();
        for text in [
            "'http://localhost:8000/a%20b?x=[1]&q=%C3%A4+%261&key=S3CRET2'",
            "-H 'Authorization: Bearer S3CRET it'\\''s'",
            "sid=S3CRET3",
        ] {
            assert!(command.contains(text), "Missing {text}:\n{command}");
        }
        assert!(!command.contains('$'));
    }
    #[test]
    fn exports_methods_and_one_authorization() {
        let of = |method: &str, body: &str| {
            let request = Request {
                method: method.into(),
                url: "http://user:pw@x/".into(),
                headers: "Authorization: Basic abc".into(),
                bearer: "t".into(),
                body: body.into(),
                ..Request::default()
            };
            export(&request, &Lookup::default(), true).unwrap()
        };
        let get = of("GET", "");
        assert_eq!(get, "curl 'http://x/' \\\n  -H 'Authorization: Bearer t'");
        assert!(of("HEAD", "").starts_with("curl --head 'http"));
        assert!(of("DELETE", "").starts_with("curl -X DELETE 'http"));
        assert!(of("GET", "b").starts_with("curl -X GET 'http"));
        assert!(of("POST", "b").starts_with("curl 'http"));
        assert!(of("POST", "").starts_with("curl -X POST 'http"));
        let undefined = Request {
            url: "{{nope}}/x".into(),
            ..Request::default()
        };
        assert!(export(&undefined, &Lookup::default(), true).is_err());
        let command = export(&undefined, &Lookup::default(), false).unwrap();
        assert!(command.starts_with("curl \"$nope\"'/x'"), "{command}");
    }
    #[test]
    fn forms_survive_a_round_trip() {
        let request = Request {
            method: "POST".into(),
            url: "http://x/up".into(),
            headers: "accept: */*\nContent-Type: multipart/form-data".into(),
            body: "note=it's; {{page}} \nat=\\@me\ntoken={{token}}\nfile=@a \"b.png\ndoc=@/d;x;type=text/x".into(),
            ..Request::default()
        };
        let request = Request {
            body: request.body.replace("@/d;x;", "@\"/d;x\";filename=y;"),
            ..request
        };
        let command = export(&request, &lookup(), false).unwrap();
        assert_eq!(
            command,
            r#"curl 'http://x/up' \
  -H 'accept: */*' \
  --form-string 'note=it'\''s; 1 ' \
  --form-string 'at=@me' \
  --form-string 'token='"$token" \
  -F 'file=@"/work/a \"b.png";type=image/png' \
  -F 'doc=@"/d;x";type=text/x;filename=y'"#
        );
        let back = imported(&command);
        assert_eq!(back.method, "POST");
        assert_eq!(back.headers, request.headers);
        assert_eq!(
            back.body,
            "note=it's; 1 \nat=\\@me\ntoken={{token}}\nfile=@\"/work/a \\\"b.png\";type=image/png\ndoc=@\"/d;x\";type=text/x;filename=y"
        );
        let imported =
            import("curl x -F a=1 -F 'b=<f' -F $'c=1\\n2' -F 'd=1;type=x/y' -F e=@- -F bad")
                .unwrap();
        assert_eq!(imported.request.body, "a=1");
        assert_eq!(imported.skipped.len(), 5, "{:?}", imported.skipped);
        assert!(import("curl x -F a=1 -d b").is_err());
    }
}
