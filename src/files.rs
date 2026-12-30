//! Paths typed by the user, and saving responses.
use crate::body::Body;
use anyhow::{Context, Result, bail};
use directories::BaseDirs;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Reads `~` and relative paths. Relative paths start at `folder`.
pub fn expand(path: &str, folder: &Path) -> Result<PathBuf> {
    let rest = path.strip_prefix('~');
    match rest {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            let home = BaseDirs::new().context("Your home folder is unknown")?;
            Ok(home.home_dir().join(rest.trim_start_matches('/')))
        }
        _ => Ok(folder.join(path)),
    }
}
/// Writes a path with `~` for the home folder.
pub fn shorten(path: &Path) -> String {
    let home = BaseDirs::new();
    match home.and_then(|home| path.strip_prefix(home.home_dir()).ok().map(PathBuf::from)) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}
#[derive(Debug, PartialEq)]
pub enum Written {
    Done(u64),
    /// A file is there already and `replace` was not set.
    Exists,
}
/// Saves a body. A failure never leaves a partial file or damages an existing one.
pub fn save(path: &Path, body: &Body, replace: bool) -> Result<Written> {
    if path.is_dir() || path.as_os_str().to_string_lossy().ends_with('/') {
        bail!("{} is a folder; add a file name", shorten(path));
    }
    // Replacing through a link must not turn the link into a file.
    let (path, existing) = match fs::metadata(path) {
        Ok(metadata) if !metadata.is_file() => bail!("{} is not a regular file", shorten(path)),
        Ok(metadata) => (fs::canonicalize(path)?, Some(metadata)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => (path.to_path_buf(), None),
        Err(error) => return Err(error).with_context(|| format!("Cannot use {}", shorten(path))),
    };
    if existing.is_some() && !replace {
        return Ok(Written::Exists);
    }
    let folder = path.parent().context("Enter a file name")?;
    if !folder.is_dir() {
        bail!("The folder {} does not exist", shorten(folder));
    }
    let mut builder = tempfile::Builder::new();
    builder.prefix(".postrust-");
    // Like other downloads, new files get the permissions that the umask allows.
    #[cfg(unix)]
    builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
    let mut file = builder
        .tempfile_in(folder)
        .with_context(|| format!("Cannot write to {}", shorten(folder)))?;
    let written = body
        .write_to(&mut file)
        .with_context(|| format!("Cannot write {}", shorten(&path)))?;
    if let Some(metadata) = existing {
        fs::set_permissions(file.path(), metadata.permissions())?;
        file.persist(&path)
            .map_err(|error| error.error)
            .with_context(|| format!("Cannot replace {}", shorten(&path)))?;
    } else if let Err(error) = file.persist_noclobber(&path) {
        if error.error.kind() == io::ErrorKind::AlreadyExists {
            return Ok(Written::Exists);
        }
        return Err(error.error).with_context(|| format!("Cannot create {}", shorten(&path)));
    }
    Ok(Written::Done(written))
}
/// Suggests a name from what the server says, the address, or the type of the content.
pub fn suggest_name(headers: &[(String, String)], url: &reqwest::Url) -> String {
    let header = |name: &str| {
        headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    };
    let segment = url
        .path_segments()
        .and_then(|mut segments| segments.rfind(|segment| !segment.is_empty()))
        .map(percent_decode);
    let name = header("content-disposition")
        .and_then(disposition_name)
        .map(|name| clean(&name))
        .filter(|name| !name.is_empty())
        .or_else(|| segment.map(|name| clean(&name)))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "response".into());
    if name.contains('.') {
        return name;
    }
    let kind = header("content-type").unwrap_or_default();
    let kind = kind.split(';').next().unwrap_or_default().trim();
    let extension = match kind.to_ascii_lowercase().as_str() {
        kind if kind.ends_with("json") => ".json",
        "text/html" => ".html",
        "text/plain" => ".txt",
        "text/csv" => ".csv",
        "image/svg+xml" => ".svg",
        kind if kind.ends_with("xml") => ".xml",
        "image/png" => ".png",
        "image/jpeg" => ".jpg",
        "image/gif" => ".gif",
        "image/webp" => ".webp",
        "application/pdf" => ".pdf",
        "application/zip" => ".zip",
        _ => "",
    };
    name + extension
}
/// Keeps a name that a server chose from leaving the folder or hiding the file.
fn clean(name: &str) -> String {
    name.rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|ch| !ch.is_control())
        .collect::<String>()
        .trim()
        .trim_start_matches(['.', '~'])
        .chars()
        .take(120)
        .collect()
}
fn disposition_name(header: &str) -> Option<String> {
    let mut plain = None;
    let mut rest = header.split_once(';')?.1;
    loop {
        let (key, after) = rest.split_once('=')?;
        let key = key.trim().to_ascii_lowercase();
        let after = after.trim_start();
        let value;
        (value, rest) = if let Some(quoted) = after.strip_prefix('"') {
            let mut value = String::new();
            let mut chars = quoted.char_indices();
            let mut end = quoted.len();
            while let Some((index, ch)) = chars.next() {
                match ch {
                    '"' => {
                        end = index + 1;
                        break;
                    }
                    '\\' => value.extend(chars.next().map(|(_, ch)| ch)),
                    ch => value.push(ch),
                }
            }
            (value, &quoted[end..])
        } else {
            let end = after.find(';').unwrap_or(after.len());
            (after[..end].trim().to_string(), &after[end..])
        };
        match key.as_str() {
            // The encoded form is the exact one when both are present.
            "filename*" => return value.splitn(3, '\'').nth(2).map(percent_decode),
            "filename" => plain = Some(value),
            _ => {}
        }
        match rest.split_once(';') {
            Some((_, after)) if after.contains('=') => rest = after,
            _ => return plain,
        }
    }
}
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut output = vec![];
    let mut index = 0;
    while index < bytes.len() {
        let code = (bytes[index] == b'%')
            .then(|| text.get(index + 1..index + 3))
            .flatten()
            .and_then(|code| u8::from_str_radix(code, 16).ok());
        output.push(code.unwrap_or(bytes[index]));
        index += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&output).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn body(bytes: &[u8]) -> Body {
        let mut body = Body::default();
        body.push(bytes, u64::MAX);
        body
    }
    #[test]
    fn names_from_servers_are_safe_and_useful() {
        let name = |disposition: &str, kind: &str, url: &str| {
            let headers = [
                ("content-disposition".to_string(), disposition.to_string()),
                ("Content-Type".to_string(), kind.to_string()),
            ];
            suggest_name(&headers, &reqwest::Url::parse(url).unwrap())
        };
        let url = "http://x/files/42?x=1";
        for (disposition, expected) in [
            (
                "attachment; filename=\"a \\\"b\\\";c.txt\"",
                "a \"b\";c.txt",
            ),
            ("attachment; filename=plain.csv; size=3", "plain.csv"),
            (
                "attachment; filename=\"x.txt\"; filename*=UTF-8''%E4%B8%96%20.pdf",
                "世 .pdf",
            ),
            ("attachment; filename=\"../../.bashrc\"", "bashrc.json"),
            ("attachment; filename=\"C:\\\\dir\\\\a.txt\"", "a.txt"),
            ("attachment; filename=\"/etc/passwd\n\"", "passwd.json"),
            ("attachment; filename=\"..\"", "42.json"),
            ("attachment; filename=", "42.json"),
            ("inline", "42.json"),
            ("attachment; broken", "42.json"),
        ] {
            let found = name(disposition, "application/problem+json; charset=x", url);
            assert_eq!(found, expected, "{disposition}");
        }
        assert_eq!(name("", "image/png", "http://x/"), "response.png");
        assert_eq!(name("", "", "http://x/a%2Fb%zz"), "b%zz");
    }
    #[test]
    fn saving_never_replaces_without_permission_and_leaves_no_partial_files() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.bin");
        let bytes = [0, 159, 146, 150, 13, 10];
        assert_eq!(save(&path, &body(&bytes), false).unwrap(), Written::Done(6));
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(save(&path, &body(b"x"), false).unwrap(), Written::Exists);
        assert_eq!(fs::read(&path).unwrap(), bytes);
        let error = save(folder.path(), &body(b"x"), true).unwrap_err();
        assert!(error.to_string().contains("is a folder"));
        let missing = folder.path().join("no/a");
        let error = save(&missing, &body(b"x"), false).unwrap_err();
        assert!(error.to_string().contains("does not exist"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::{PermissionsExt, symlink};
            fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
            let link = folder.path().join("link");
            symlink(&path, &link).unwrap();
            assert_eq!(save(&link, &body(b"new"), true).unwrap(), Written::Done(3));
            assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
            assert_eq!(fs::read(&path).unwrap(), b"new");
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o640);
            assert!(save(Path::new("/dev/null"), &body(b"x"), true).is_err());
            fs::remove_file(link).unwrap();
        }
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }
    #[test]
    fn home_and_relative_paths_expand() {
        let folder = Path::new("/work/api");
        assert_eq!(expand("a/b", folder).unwrap(), Path::new("/work/api/a/b"));
        assert_eq!(expand("/x", folder).unwrap(), Path::new("/x"));
        assert_eq!(expand("~x", folder).unwrap(), Path::new("/work/api/~x"));
        let home = expand("~", folder).unwrap();
        assert_eq!(expand("~/x", folder).unwrap(), home.join("x"));
        assert_eq!(shorten(&home.join("x/y")), "~/x/y");
        assert_eq!(shorten(Path::new("/x")), "/x");
    }
}
