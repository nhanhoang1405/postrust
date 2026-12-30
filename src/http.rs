use crate::{
    body::{self, Body, size_label},
    files, json,
    model::Request,
    multipart,
    variables::Lookup,
};
use anyhow::{Context, Result, bail};
use reqwest::{
    Client, Method,
    header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue},
};
use std::{
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tokio::{
    sync::Notify,
    time::{Instant, timeout_at},
};

/// How long to wait, and how much to keep.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Until the response, or its preview when it is longer, has arrived.
    pub answer: Duration,
    /// Between two parts of a long response, after its preview.
    pub idle: Duration,
    /// For everything.
    pub total: Duration,
    pub size: u64,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            answer: Duration::from_secs(30),
            idle: Duration::from_secs(30),
            total: Duration::from_secs(300),
            size: 100 * 1024 * 1024,
        }
    }
}
/// Shared with the interface while a response arrives.
#[derive(Debug, Default)]
pub struct Progress {
    received: AtomicU64,
    stop: Notify,
}
impl Progress {
    /// Bytes received so far, once the preview is complete and only the rest is missing.
    pub fn past_preview(&self) -> Option<u64> {
        Some(self.received.load(Ordering::Relaxed)).filter(|n| *n > body::PREVIEW as u64)
    }
    /// Ends the transfer but keeps what has arrived.
    pub fn stop(&self) {
        self.stop.notify_one();
    }
}
#[derive(Debug, Default)]
pub struct Response {
    pub status: String,
    pub headers: String,
    /// The preview as readable text.
    pub body: String,
    pub raw: Body,
    pub elapsed_ms: u128,
    pub success: bool,
    pub header_list: Vec<(String, String)>,
    /// A file name for saving the body.
    pub file_name: String,
}
pub fn client() -> Result<Client> {
    Ok(Client::builder()
        .connect_timeout(Duration::from_secs(10))
        // Inspect redirects instead of silently forwarding credentials to another host.
        .redirect(reqwest::redirect::Policy::none())
        .build()?)
}
/// A request ready to send, with anything the user should know about how it was built.
#[derive(Debug)]
pub struct Prepared {
    pub request: reqwest::Request,
    pub note: Option<&'static str>,
    pub limits: Limits,
}
/// Relative paths of uploaded files start at `folder`.
pub fn build(
    client: &Client,
    request: &Request,
    lookup: &Lookup,
    folder: &Path,
) -> Result<Prepared> {
    let method = Method::from_bytes(request.method.as_bytes())?;
    let mut url = reqwest::Url::parse(&lookup.resolve(&request.url)?)
        .context("Enter an absolute HTTP(S) URL")?;
    if !matches!(url.scheme(), "http" | "https") {
        bail!("Only HTTP and HTTPS URLs are supported");
    }
    for line in request
        .params
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let (key, value) = line
            .split_once('=')
            .context("Query parameters use one key=value per line")?;
        url.query_pairs_mut()
            .append_pair(&lookup.resolve(key.trim())?, &lookup.resolve(value)?);
    }
    let mut headers = HeaderMap::new();
    for line in request
        .headers
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let (key, value) = line
            .split_once(':')
            .context("Headers use one Name: value per line")?;
        headers.append(
            HeaderName::from_bytes(lookup.resolve(key.trim())?.as_bytes())
                .context("Invalid header name")?,
            HeaderValue::from_str(&lookup.resolve(value.trim())?)
                .context("Invalid header value")?,
        );
    }
    let mut limits = Limits::default();
    let is_form = headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(multipart::is_form);
    let mut builder = client.request(method, url);
    if is_form && !request.body.is_empty() {
        let (form, has_files) = multipart::form(&request.body, lookup, folder)?;
        // Replaced by a type that names the boundary between the fields.
        headers.remove(CONTENT_TYPE);
        builder = builder.headers(headers).multipart(form);
        if has_files {
            // Sending the files counts as waiting for the answer.
            limits.answer = limits.total;
        }
    } else {
        builder = builder.headers(headers);
        if !request.body.is_empty() {
            builder = builder.body(lookup.resolve(&request.body)?);
        }
    }
    let mut built = builder.build().context("Cannot build request")?;
    let mut note = None;
    if !request.bearer.trim().is_empty() {
        let token = lookup.resolve(request.bearer.trim())?;
        let mut value = HeaderValue::from_str(&format!("Bearer {token}"))
            .context("The Auth token contains characters that headers do not allow")?;
        value.set_sensitive(true);
        // Replaces credentials from the Headers tab or the URL: servers reject two of these.
        if built.headers_mut().insert(AUTHORIZATION, value).is_some() {
            note = Some("Auth tab replaced the other Authorization value");
        }
    }
    Ok(Prepared {
        request: built,
        note,
        limits,
    })
}
pub async fn execute(
    client: Client,
    request: reqwest::Request,
    limits: Limits,
    progress: &Progress,
) -> Result<Response> {
    let started = Instant::now();
    let deadline = started + limits.answer;
    let late = || {
        format!(
            "No complete response in {} seconds",
            limits.answer.as_secs()
        )
    };
    let mut response = timeout_at(deadline, client.execute(request))
        .await
        .ok()
        .with_context(late)?
        .context("Request failed")?;
    let status = response.status().to_string();
    let success = response.status().is_success();
    let is_json = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.to_ascii_lowercase().contains("json"));
    let header_list: Vec<_> = response
        .headers()
        .iter()
        .map(|(key, value)| {
            let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
            (key.to_string(), value)
        })
        .collect();
    let headers = header_list
        .iter()
        .map(|(key, value)| format!("{key}: {value}"))
        .collect::<Vec<_>>()
        .join("\n");
    let file_name = files::suggest_name(&header_list, response.url());
    let mut raw = Body::default();
    loop {
        // With the preview complete, a problem only shortens the copy that can be saved.
        let extra = raw.longer_than_preview();
        let until = if extra {
            (Instant::now() + limits.idle).min(started + limits.total)
        } else {
            deadline
        };
        let chunk = tokio::select! {
            chunk = timeout_at(until, response.chunk()) => chunk,
            () = progress.stop.notified(), if extra => {
                raw.mark_missing("stopped");
                break;
            }
        };
        match chunk {
            Ok(Ok(Some(chunk))) => {
                if !raw.push(&chunk, limits.size) {
                    break;
                }
                progress.received.store(raw.size(), Ordering::Relaxed);
            }
            Ok(Ok(None)) => break,
            Ok(Err(error)) if extra => {
                let error = anyhow::Error::from(error);
                raw.mark_missing(format!("connection failed: {error:#}"));
                break;
            }
            Ok(Err(error)) => return Err(error).context("Reading response failed"),
            Err(_) if extra => {
                raw.mark_missing("took too long");
                break;
            }
            Err(_) => bail!(late()),
        }
    }
    let kind = header_list
        .iter()
        .find(|(name, _)| name == CONTENT_TYPE.as_str())
        .map_or("no content type", |(_, value)| value.as_str());
    let body = if is_binary(raw.preview()) {
        format!(
            "Binary response: {kind}, {}.\nPress Ctrl+O to save it as a file.",
            size_label(raw.size())
        )
    } else {
        let text = String::from_utf8_lossy(raw.preview());
        if raw.longer_than_preview() && is_json {
            json::pretty_prefix(&text)
        } else {
            json::pretty(&text)
        }
        .unwrap_or_else(|| text.into_owned())
    };
    Ok(Response {
        status,
        headers,
        body,
        raw,
        elapsed_ms: started.elapsed().as_millis(),
        success,
        header_list,
        file_name,
    })
}
/// Text does not contain zero bytes; nearly every other format does, early on.
fn is_binary(preview: &[u8]) -> bool {
    preview.iter().take(8000).any(|byte| *byte == 0)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::PREVIEW;
    fn build(client: &Client, request: &Request, lookup: &Lookup) -> Result<Prepared> {
        super::build(client, request, lookup, Path::new("/"))
    }
    async fn execute(client: Client, request: reqwest::Request) -> Result<Response> {
        super::execute(client, request, Limits::default(), &Progress::default()).await
    }
    fn local() -> Lookup {
        Lookup::of(&[("base_url", "http://localhost:8000")])
    }
    async fn read_headers(socket: &mut tokio::net::TcpStream) -> String {
        use tokio::io::AsyncReadExt;
        let mut headers = Vec::new();
        while !headers.ends_with(b"\r\n\r\n") {
            headers.push(socket.read_u8().await.unwrap());
            assert!(headers.len() < 65536);
        }
        String::from_utf8(headers).unwrap()
    }
    #[test]
    fn new_requests_send_wildcard_accept_and_json_content_type() {
        let request = Request::default();
        let client = client().unwrap();
        let built = build(&client, &request, &local()).unwrap().request;
        assert_eq!(built.headers()["accept"], "*/*");
        assert_eq!(built.headers()["content-type"], "application/json");
        let saved: Request = serde_json::from_str(r#"{"headers":"Accept: text/plain"}"#).unwrap();
        assert_eq!(saved.headers, "Accept: text/plain");
    }
    #[test]
    fn builds_encoded_parameters_headers_body_and_auth() {
        let request = Request {
            method: "POST".into(),
            url: "{{base_url}}/echo?existing=yes".into(),
            params: "q=hello & 世界\nq=second".into(),
            headers: "Content-Type: application/json\nX-Test: {{base_url}}".into(),
            body: "{\"url\":\"{{base_url}}\"}".into(),
            bearer: "abc123".into(),
            ..Request::default()
        };
        let built = build(&client().unwrap(), &request, &local())
            .unwrap()
            .request;
        assert_eq!(built.method(), Method::POST);
        assert_eq!(
            built.url().query_pairs().collect::<Vec<_>>()[1].1,
            "hello & 世界"
        );
        assert_eq!(built.headers()["authorization"], "Bearer abc123");
        assert!(
            std::str::from_utf8(built.body().unwrap().as_bytes().unwrap())
                .unwrap()
                .contains("http://localhost:8000")
        );
    }
    #[test]
    fn auth_tab_sends_one_authorization_header_and_reports_what_it_replaced() {
        let client = client().unwrap();
        let mut request = Request {
            url: "http://user:password@localhost/".into(),
            headers: "Authorization: Basic abc".into(),
            bearer: "token".into(),
            ..Request::default()
        };
        for expected in [true, true, false] {
            let built = build(&client, &request, &local()).unwrap();
            let values: Vec<_> = built
                .request
                .headers()
                .get_all(AUTHORIZATION)
                .iter()
                .collect();
            assert_eq!(values, ["Bearer token"]);
            assert_eq!(built.note.is_some(), expected);
            if request.headers.is_empty() {
                request.url = "http://localhost/".into();
            }
            request.headers.clear();
        }
        request.bearer.clear();
        request.headers = "Authorization: Basic abc".into();
        let built = build(&client, &request, &local()).unwrap();
        assert_eq!(built.request.headers()[AUTHORIZATION], "Basic abc");
        assert!(built.note.is_none());
    }
    #[test]
    fn rejects_invalid_headers_missing_variables_and_non_http_urls() {
        let client = client().unwrap();
        let mut request = Request {
            url: "file:///tmp/file".into(),
            ..Request::default()
        };
        assert!(build(&client, &request, &local()).is_err());
        request.url = "https://{{missing}}".into();
        assert!(build(&client, &request, &local()).is_err());
        request.url = "http://localhost".into();
        request.headers = "Broken header".into();
        assert!(build(&client, &request, &local()).is_err());
    }
    #[tokio::test]
    async fn local_http_server_receives_request_and_error_status_is_a_response() {
        use tokio::io::AsyncWriteExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let incoming = read_headers(&mut socket).await;
            socket.write_all(b"HTTP/1.1 422 Unprocessable Entity\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}").await.unwrap();
            incoming
        });
        let request = Request {
            url: format!("http://{address}/echo"),
            bearer: "token".into(),
            ..Request::default()
        };
        let client = client().unwrap();
        let response = execute(
            client.clone(),
            build(&client, &request, &local()).unwrap().request,
        )
        .await
        .unwrap();
        assert!(response.status.starts_with("422"));
        assert!(response.body.contains("\n  \"ok\": true"));
        assert_eq!(response.raw.size(), 11);
        assert!(
            server
                .await
                .unwrap()
                .contains("authorization: Bearer token")
        );
    }
    /// Answers once with a declared length, which can be more than what is sent.
    async fn serve(length: usize, body: Vec<u8>, stay_open: bool) -> Request {
        use tokio::io::AsyncWriteExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            read_headers(&mut socket).await;
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n");
            socket.write_all(head.as_bytes()).await.unwrap();
            let _ = socket.write_all(&body).await;
            if stay_open {
                tokio::time::sleep(Duration::from_secs(60)).await;
            }
        });
        Request {
            url: format!("http://{address}/data.bin"),
            ..Request::default()
        }
    }
    async fn fetch(request: &Request, limits: Limits, progress: &Progress) -> Result<Response> {
        let client = client().unwrap();
        let built = build(&client, request, &local()).unwrap();
        super::execute(client, built.request, limits, progress).await
    }
    fn saved(response: &Response) -> Vec<u8> {
        let mut bytes = vec![];
        response.raw.write_to(&mut bytes).unwrap();
        bytes
    }
    #[tokio::test]
    async fn long_responses_show_a_preview_and_keep_every_byte() {
        let data: Vec<u8> = (0..PREVIEW + 300_000)
            .map(|i| b'a' + (i % 23) as u8)
            .collect();
        let request = serve(data.len(), data.clone(), false).await;
        let progress = Progress::default();
        let response = fetch(&request, Limits::default(), &progress).await.unwrap();
        assert_eq!(response.raw.size(), data.len() as u64);
        assert_eq!(response.body.len(), PREVIEW);
        assert_eq!(response.raw.missing(), None);
        assert_eq!(response.file_name, "data.bin");
        assert_eq!(progress.past_preview(), Some(data.len() as u64));
        assert!(saved(&response) == data);
        let limits = Limits {
            size: PREVIEW as u64 + 5,
            ..Limits::default()
        };
        let request = serve(data.len(), data.clone(), false).await;
        let response = fetch(&request, limits, &Progress::default()).await.unwrap();
        assert!(response.raw.missing().unwrap().contains("are kept"));
        assert!(saved(&response) == data[..PREVIEW + 5]);
    }
    #[tokio::test]
    async fn a_stalled_or_stopped_transfer_keeps_the_preview() {
        let sent = PREVIEW + 10;
        let limits = Limits {
            idle: Duration::from_millis(100),
            ..Limits::default()
        };
        let request = serve(sent + 1, vec![b'x'; sent], true).await;
        let response = fetch(&request, limits, &Progress::default()).await.unwrap();
        assert_eq!(response.raw.missing(), Some("took too long"));
        assert_eq!(saved(&response).len(), sent);
        let request = serve(sent + 1, vec![b'x'; sent], true).await;
        let progress = Progress::default();
        let stop = async {
            while progress.past_preview().is_none() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            progress.stop();
        };
        let (response, ()) = tokio::join!(fetch(&request, Limits::default(), &progress), stop);
        assert_eq!(response.unwrap().raw.missing(), Some("stopped"));
        let request = serve(sent + 1, vec![b'x'; sent], false).await;
        let progress = Progress::default();
        let response = fetch(&request, Limits::default(), &progress).await.unwrap();
        assert!(
            response
                .raw
                .missing()
                .unwrap()
                .contains("connection failed")
        );
        // Before the preview is complete there is nothing reliable to show.
        let limits = Limits {
            answer: Duration::from_millis(100),
            ..Limits::default()
        };
        let request = serve(10, vec![b'x'; 5], true).await;
        let error = fetch(&request, limits, &Progress::default()).await;
        assert!(
            error
                .unwrap_err()
                .to_string()
                .contains("No complete response")
        );
    }
    #[tokio::test]
    async fn binary_responses_are_described_and_kept_exactly() {
        let bytes = vec![0x89, b'P', b'N', b'G', 0, 0xff, 13, 10];
        let request = serve(bytes.len(), bytes.clone(), false).await;
        let progress = Progress::default();
        let response = fetch(&request, Limits::default(), &progress).await.unwrap();
        assert!(
            response
                .body
                .starts_with("Binary response: no content type, 8 bytes")
        );
        assert_eq!(saved(&response), bytes);
        assert!(!is_binary("Grüße 世界\r\n".as_bytes()));
    }
    #[tokio::test]
    async fn forms_are_sent_as_browsers_do() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("ä b.png"), [1, 0, 2]).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let request = Request {
            method: "POST".into(),
            url: format!("http://{}", listener.local_addr().unwrap()),
            headers: "Content-Type: multipart/form-data\nX-A: 1".into(),
            body: "na\"me=世 {{base_url}}\nfile=@ä b.png\nraw=@ä b.png;type=text/plain".into(),
            ..Request::default()
        };
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let headers = read_headers(&mut socket).await.to_ascii_lowercase();
            let header = |name: &str| {
                let mut values = headers.lines().filter_map(|l| l.strip_prefix(name));
                let value = values.next().unwrap().to_string();
                assert!(values.next().is_none(), "{name} is sent once");
                value
            };
            let mut body = vec![0; header("content-length: ").parse().unwrap()];
            socket.read_exact(&mut body).await.unwrap();
            let boundary = header("content-type: multipart/form-data; boundary=");
            assert!(headers.contains("x-a: 1"));
            socket.write_all(b"HTTP/1.1 204 OK\r\n\r\n").await.unwrap();
            (boundary, String::from_utf8(body).unwrap())
        });
        let client = client().unwrap();
        let built = super::build(&client, &request, &local(), folder.path()).unwrap();
        assert_eq!(built.limits.answer, built.limits.total);
        execute(client, built.request).await.unwrap();
        let (boundary, body) = server.await.unwrap();
        let part = |head: &str, content: &str| {
            format!("--{boundary}\r\nContent-Disposition: form-data; {head}\r\n\r\n{content}\r\n")
        };
        let expected = part("name=\"na%22me\"", "世 http://localhost:8000")
            + &part(
                "name=\"file\"; filename=\"ä b.png\"\r\nContent-Type: image/png",
                "\u{1}\0\u{2}",
            )
            + &part(
                "name=\"raw\"; filename=\"ä b.png\"\r\nContent-Type: text/plain",
                "\u{1}\0\u{2}",
            )
            + &format!("--{boundary}--\r\n");
        assert_eq!(body, expected);
        // A type that names its boundary comes with an encoded body.
        let request = Request {
            headers: "Content-Type: multipart/form-data; boundary=x".into(),
            body: "--x--".into(),
            ..request
        };
        let built = build(&super::client().unwrap(), &request, &local()).unwrap();
        assert_eq!(built.request.body().unwrap().as_bytes().unwrap(), b"--x--");
    }
}
