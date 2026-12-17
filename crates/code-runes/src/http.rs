//! The MCP server over HTTP: the Streamable HTTP transport, stateless.
//!
//! One endpoint, `/mcp`. A client POSTs one JSON-RPC message (or an array
//! of them) and gets the response back as `application/json`; a
//! notification gets `202 Accepted` and no body. The server never opens an
//! event stream, so `GET /mcp` is `405`. `GET /` answers `200` for health
//! checks.
//!
//! With a token ([`TOKEN_ENV`]), `/mcp` wants `Authorization: Bearer TOKEN`,
//! and `/mcp/TOKEN` is the same endpoint for clients that can only be given
//! a URL, such as a chat app's custom connector. Any other path is `404`.
//!
//! Serve the hosted profile ([`Profile::hosted`]) to anything remote: it
//! reads no files. The local profile is refused unless the server listens on
//! a loopback address, and then any request from a browser page on another
//! origin is refused too, so a web page cannot reach your files through it.

use std::io::Read;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::sync::Arc;

use serde_json::{json, Value};

use crate::mcp::{handle_with, Profile};

/// Environment variable holding the token the server requires, if any.
pub const TOKEN_ENV: &str = "CODE_RUNES_HTTP_TOKEN";

/// The largest request body read, in bytes.
pub const MAX_BODY: usize = 1 << 20;

/// One HTTP request, as the router sees it.
#[derive(Debug, Clone, Default)]
pub struct Request {
    /// `GET`, `POST`, ...
    pub method: String,
    /// The path, without the query.
    pub path: String,
    /// The `Authorization` header, if any.
    pub authorization: Option<String>,
    /// The `Origin` header, if any.
    pub origin: Option<String>,
    /// The body, at most [`MAX_BODY`] bytes.
    pub body: Vec<u8>,
}

/// One HTTP response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    /// The status code.
    pub status: u16,
    /// The content type, if there is a body.
    pub content_type: Option<&'static str>,
    /// The body.
    pub body: String,
    /// The `Allow` header, for a 405.
    pub allow: Option<&'static str>,
}

impl Response {
    fn text(status: u16, body: &str) -> Self {
        Response {
            status,
            content_type: Some("text/plain; charset=utf-8"),
            body: format!("{body}\n"),
            allow: None,
        }
    }

    fn json(status: u16, v: &Value) -> Self {
        Response {
            status,
            content_type: Some("application/json"),
            body: v.to_string(),
            allow: None,
        }
    }

    fn empty(status: u16) -> Self {
        Response {
            status,
            content_type: None,
            body: String::new(),
            allow: None,
        }
    }
}

/// Whether `token` is the one the server holds. Compares every byte, so the
/// time taken does not say how much of a guess was right.
fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = (a.len() != b.len()) as u8;
    for i in 0..a.len().max(b.len()) {
        diff |= a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0);
    }
    diff == 0
}

/// `%XX` escapes decoded, so a token with `+`, `/` or `=` (such as a
/// base64 one) still matches when a client escaped it in the URL. A bad
/// escape is left as it is.
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        match (
            b[i],
            b.get(i + 1).and_then(|&c| hex(c)),
            b.get(i + 2).and_then(|&c| hex(c)),
        ) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            (c, _, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether `origin` is a page served from this machine.
fn local_origin(origin: &str) -> bool {
    let rest = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
        .unwrap_or("");
    let host = match rest.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => rest.split([':', '/']).next().unwrap_or(""),
    };
    host == "localhost"
        || host
            .parse::<IpAddr>()
            .map(|ip| ip.is_loopback())
            .unwrap_or(false)
}

/// Answer one request. `token` is the token the server requires, if any.
pub fn route(profile: &Profile, token: Option<&str>, req: &Request) -> Response {
    let path = req.path.split('?').next().unwrap_or("");
    let path = if path.len() > 1 {
        path.trim_end_matches('/')
    } else {
        path
    };
    if path == "/" || path.is_empty() {
        return match req.method.as_str() {
            "GET" | "HEAD" => Response::text(200, "code-runes MCP server: POST JSON-RPC to /mcp"),
            _ => Response::text(404, "not found"),
        };
    }
    let authorized = match (path, token) {
        ("/mcp", None) => true,
        ("/mcp", Some(t)) => req
            .authorization
            .as_deref()
            .and_then(|a| a.strip_prefix("Bearer "))
            .is_some_and(|given| same(given.trim(), t)),
        (p, Some(t)) => match p.strip_prefix("/mcp/") {
            Some(given) => same(given, t) || same(&percent_decode(given), t),
            None => return Response::text(404, "not found"),
        },
        _ => return Response::text(404, "not found"),
    };
    if !authorized {
        return if path == "/mcp" {
            Response::text(401, "unauthorized: send Authorization: Bearer TOKEN")
        } else {
            Response::text(404, "not found")
        };
    }
    if profile.reads_files() {
        if let Some(o) = req.origin.as_deref() {
            if !local_origin(o) {
                return Response::text(403, "forbidden: a page on another origin");
            }
        }
    }
    if req.method != "POST" {
        let mut r = Response::text(405, "method not allowed: POST JSON-RPC here");
        r.allow = Some("POST");
        return r;
    }
    let msg: Value = match serde_json::from_slice(&req.body) {
        Ok(v) => v,
        Err(e) => {
            return Response::json(
                400,
                &json!({"jsonrpc": "2.0", "id": null,
                    "error": {"code": -32700, "message": format!("parse error: {e}")}}),
            )
        }
    };
    match msg {
        Value::Array(batch) => {
            let replies: Vec<Value> = batch
                .iter()
                .filter_map(|m| handle_with(profile, m))
                .collect();
            if replies.is_empty() {
                Response::empty(202)
            } else {
                Response::json(200, &Value::Array(replies))
            }
        }
        one => match handle_with(profile, &one) {
            Some(r) => Response::json(200, &r),
            None => Response::empty(202),
        },
    }
}

/// How to serve.
#[derive(Debug, Clone)]
pub struct Options {
    /// Address to listen on, such as `127.0.0.1:8787` or `0.0.0.0:8080`.
    pub addr: String,
    /// The token to require; see the module docs.
    pub token: Option<String>,
    /// Worker threads.
    pub threads: usize,
}

/// Whether every address `addr` resolves to is a loopback address.
pub fn is_loopback(addr: &str) -> bool {
    match addr.to_socket_addrs() {
        Ok(mut it) => {
            let all: Vec<SocketAddr> = it.by_ref().collect();
            !all.is_empty() && all.iter().all(|a| a.ip().is_loopback())
        }
        Err(_) => false,
    }
}

/// Serve `profile` over HTTP until the process ends. Prints the endpoint
/// on stderr once listening.
pub fn serve_http(profile: Profile, opts: Options) -> Result<(), String> {
    if profile.reads_files() && !is_loopback(&opts.addr) {
        return Err(format!(
            "--files serves your files: listen on a loopback address (127.0.0.1:PORT), not {}",
            opts.addr
        ));
    }
    let server = tiny_http::Server::http(&opts.addr).map_err(|e| format!("{}: {e}", opts.addr))?;
    let at = match server.server_addr() {
        tiny_http::ListenAddr::IP(a) => a.to_string(),
        #[allow(unreachable_patterns)]
        other => format!("{other:?}"),
    };
    eprintln!(
        "code-runes: MCP over HTTP at http://{at}/mcp ({} tools{})",
        if profile.reads_files() {
            "local"
        } else {
            "hosted"
        },
        if opts.token.is_some() {
            ", token required"
        } else {
            ""
        }
    );
    let server = Arc::new(server);
    let profile = Arc::new(profile);
    let token = Arc::new(opts.token);
    let workers: Vec<_> = (0..opts.threads.max(1))
        .map(|_| {
            let (server, profile, token) = (server.clone(), profile.clone(), token.clone());
            std::thread::spawn(move || loop {
                match server.recv() {
                    Ok(rq) => answer(&profile, token.as_deref(), rq),
                    Err(e) => eprintln!("code-runes: {e}"),
                }
            })
        })
        .collect();
    for w in workers {
        let _ = w.join();
    }
    Ok(())
}

fn header(rq: &tiny_http::Request, name: &'static str) -> Option<String> {
    rq.headers()
        .iter()
        .find(|h| h.field.equiv(name))
        .map(|h| h.value.as_str().to_string())
}

fn answer(profile: &Profile, token: Option<&str>, mut rq: tiny_http::Request) {
    let mut body = Vec::new();
    let too_big = match rq
        .as_reader()
        .take(MAX_BODY as u64 + 1)
        .read_to_end(&mut body)
    {
        Ok(n) => n > MAX_BODY,
        Err(_) => {
            let _ = rq.respond(tiny_http::Response::empty(400));
            return;
        }
    };
    let resp = if too_big {
        Response::text(413, "request body too large")
    } else {
        let req = Request {
            method: rq.method().as_str().to_ascii_uppercase(),
            path: rq.url().to_string(),
            authorization: header(&rq, "Authorization"),
            origin: header(&rq, "Origin"),
            body,
        };
        route(profile, token, &req)
    };
    let mut out = tiny_http::Response::from_string(resp.body).with_status_code(resp.status);
    if let Some(ct) = resp.content_type {
        if let Ok(h) = tiny_http::Header::from_bytes("Content-Type", ct) {
            out = out.with_header(h);
        }
    }
    if let Some(allow) = resp.allow {
        if let Ok(h) = tiny_http::Header::from_bytes("Allow", allow) {
            out = out.with_header(h);
        }
    }
    let _ = rq.respond(out);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(path: &str, body: &str) -> Request {
        Request {
            method: "POST".into(),
            path: path.into(),
            body: body.as_bytes().to_vec(),
            ..Default::default()
        }
    }

    #[test]
    fn token_by_header_or_path() {
        let p = Profile::hosted();
        let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        assert_eq!(route(&p, None, &post("/mcp", ping)).status, 200);
        assert_eq!(route(&p, Some("s3cret"), &post("/mcp", ping)).status, 401);
        let mut with = post("/mcp", ping);
        with.authorization = Some("Bearer s3cret".into());
        assert_eq!(route(&p, Some("s3cret"), &with).status, 200);
        with.authorization = Some("Bearer s3cre".into());
        assert_eq!(route(&p, Some("s3cret"), &with).status, 401);
        assert_eq!(
            route(&p, Some("s3cret"), &post("/mcp/s3cret", ping)).status,
            200
        );
        assert_eq!(
            route(&p, Some("s3cret"), &post("/mcp/nope", ping)).status,
            404
        );
        assert_eq!(route(&p, None, &post("/mcp/s3cret", ping)).status, 404);
        // A base64 token, as Render's generateValue makes, raw or escaped.
        let b64 = "a+b/c9==";
        assert_eq!(
            route(&p, Some(b64), &post("/mcp/a+b/c9==", ping)).status,
            200
        );
        assert_eq!(
            route(&p, Some(b64), &post("/mcp/a%2Bb%2Fc9%3D%3D", ping)).status,
            200
        );
        assert_eq!(
            route(&p, Some(b64), &post("/mcp/a+b/c9=", ping)).status,
            404
        );
        assert_eq!(route(&p, None, &post("/other", ping)).status, 404);
    }

    #[test]
    fn notifications_get_202_and_get_gets_405() {
        let p = Profile::hosted();
        let n = route(
            &p,
            None,
            &post(
                "/mcp",
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            ),
        );
        assert_eq!((n.status, n.body.as_str()), (202, ""));
        let mut get = post("/mcp", "");
        get.method = "GET".into();
        let r = route(&p, None, &get);
        assert_eq!((r.status, r.allow), (405, Some("POST")));
        get.path = "/".into();
        assert_eq!(route(&p, None, &get).status, 200);
        assert_eq!(route(&p, None, &post("/mcp", "{nope")).status, 400);
    }

    #[test]
    fn local_profile_refuses_other_origins() {
        let p = Profile::local(crate::Config::new(std::path::Path::new(".")));
        let mut r = post("/mcp", r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#);
        r.origin = Some("https://evil.example".into());
        assert_eq!(route(&p, None, &r).status, 403);
        r.origin = Some("http://localhost:5173".into());
        assert_eq!(route(&p, None, &r).status, 200);
        r.origin = Some("http://[::1]:5173".into());
        assert_eq!(route(&p, None, &r).status, 200);
        // The hosted profile reads nothing, so any origin may call it.
        r.origin = Some("https://claude.ai".into());
        assert_eq!(route(&Profile::hosted(), None, &r).status, 200);
    }

    #[test]
    fn loopback_check() {
        assert!(is_loopback("127.0.0.1:8787"));
        assert!(is_loopback("[::1]:8787"));
        assert!(!is_loopback("0.0.0.0:8787"));
        assert!(!is_loopback("not an address"));
    }

    #[test]
    fn same_compares_whole_strings() {
        assert!(same("abc", "abc"));
        assert!(!same("abc", "abd"));
        assert!(!same("abc", "abcd"));
        assert!(!same("", "a"));
    }
}
