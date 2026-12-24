//! `code-runes mcp --http`: a real server on a loopback port, spoken to over
//! plain HTTP/1.1, the way a remote MCP client (a custom connector) does.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

struct Server {
    child: Child,
    addr: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start(token: Option<&str>, extra: &[&str]) -> Result<Server, String> {
    start_under(&[], token, extra)
}

/// [`start`], with the server run by the command `under`, such as `prlimit`.
fn start_under(under: &[&str], token: Option<&str>, extra: &[&str]) -> Result<Server, String> {
    let packs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/assistant.json");
    let binary = env!("CARGO_BIN_EXE_code-runes");
    let mut cmd = match under.split_first() {
        Some((program, args)) => {
            let mut cmd = Command::new(program);
            cmd.args(args).arg(binary);
            cmd
        }
        None => Command::new(binary),
    };
    cmd.args(["mcp", "--http", "127.0.0.1:0"])
        .args(extra)
        .env("CODE_RUNES_PACKS", packs)
        .env_remove("CODE_RUNES_AGREEMENT")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    match token {
        Some(t) => cmd.env("CODE_RUNES_HTTP_TOKEN", t),
        None => cmd.env_remove("CODE_RUNES_HTTP_TOKEN"),
    };
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(child.stderr.take().unwrap())
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    let addr = line
        .split("http://")
        .nth(1)
        .and_then(|r| r.split("/mcp").next())
        .map(str::to_string);
    match addr {
        Some(addr) => Ok(Server { child, addr }),
        None => {
            let _ = child.kill();
            let _ = child.wait();
            Err(line)
        }
    }
}

/// One request; the status and the body.
fn send(
    addr: &str,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> (u16, String) {
    let mut s = TcpStream::connect(addr).unwrap();
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    req.push_str(body);
    s.write_all(req.as_bytes()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    let status = out
        .split(' ')
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    let body = out.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    (status, body)
}

fn rpc(addr: &str, path: &str, msg: Value) -> Value {
    let (status, body) = send(addr, "POST", path, &[], &msg.to_string());
    assert_eq!(status, 200, "{body}");
    serde_json::from_str(&body).unwrap()
}

fn call(addr: &str, path: &str, tool: &str, args: Value) -> (bool, String) {
    let r = rpc(
        addr,
        path,
        json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":tool,"arguments":args}}),
    );
    let res = &r["result"];
    (
        res["isError"].as_bool().unwrap(),
        res["content"][0]["text"].as_str().unwrap().to_string(),
    )
}

#[test]
fn hosted_server_speaks_mcp_over_http_without_files() {
    let s = start(Some("t0k3n"), &[]).unwrap();
    let path = "/mcp/t0k3n";

    let init = rpc(
        &s.addr,
        path,
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}),
    );
    assert_eq!(init["result"]["serverInfo"]["name"], "code-runes");
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    let (status, body) = send(
        &s.addr,
        "POST",
        path,
        &[],
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
    );
    assert_eq!((status, body.as_str()), (202, ""));

    let list = rpc(
        &s.addr,
        path,
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
    );
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(!names.contains(&"runes_batch"), "{names:?}");
    for want in [
        "runes_check",
        "runes_explain",
        "runes_glyphs",
        "runes_guide",
    ] {
        assert!(names.contains(&want), "{names:?}");
    }

    // Asking for a file lookup anyway gets a refusal, not a file.
    let (err, text) = call(
        &s.addr,
        path,
        "runes_batch",
        json!({"stream":"[READ:span0=Cargo.toml]"}),
    );
    assert!(err);
    assert!(text.contains("reads no files"), "{text}");

    // A domain pack named in CODE_RUNES_PACKS is served.
    let (err, text) = call(&s.addr, path, "runes_guide", json!({"pack":"assistant"}));
    assert!(!err, "{text}");
    assert!(text.contains("REMIND"), "{text}");
    let (err, text) = call(
        &s.addr,
        path,
        "runes_check",
        json!({"stream":"[REMIND:what=call the dentist:on=2027-01-04:at=0900]"}),
    );
    assert!(!err, "{text}");
    let (err, text) = call(
        &s.addr,
        path,
        "runes_check",
        json!({"stream":"[REMIND:what=call the dentist:on=2027-02-30]"}),
    );
    assert!(err);
    assert!(text.contains("want a real date"), "{text}");

    // Glyph form out, and back through explain.
    let (err, glyphs) = call(
        &s.addr,
        path,
        "runes_glyphs",
        json!({"stream":"[PLAN:goal=move:step0=pack:step1=ship]"}),
    );
    assert!(!err, "{glyphs}");
    assert!(!glyphs.starts_with("[PLAN"), "{glyphs}");
    let (err, text) = call(&s.addr, path, "runes_explain", json!({ "stream": glyphs }));
    assert!(!err, "{text}");
    assert_eq!(text, "Plan move: 1) pack, 2) ship.");
    let (err, ascii) = call(
        &s.addr,
        path,
        "runes_glyphs",
        json!({"stream": glyphs, "to": "ascii"}),
    );
    assert!(!err);
    assert_eq!(ascii, "[PLAN:goal=move:step0=pack:step1=ship]");

    // The token guards the endpoint.
    let ping = r#"{"jsonrpc":"2.0","id":3,"method":"ping"}"#;
    assert_eq!(send(&s.addr, "POST", "/mcp", &[], ping).0, 401);
    assert_eq!(
        send(
            &s.addr,
            "POST",
            "/mcp",
            &[("Authorization", "Bearer t0k3n")],
            ping
        )
        .0,
        200
    );
    assert_eq!(send(&s.addr, "POST", "/mcp/wrong", &[], ping).0, 404);
    assert_eq!(send(&s.addr, "GET", path, &[], "").0, 405);
    assert_eq!(send(&s.addr, "GET", "/", &[], "").0, 200);
}

#[test]
fn files_over_http_only_on_loopback() {
    // On a loopback port, --files serves runes_batch.
    let s = start(None, &["--files"]).unwrap();
    let list = rpc(
        &s.addr,
        "/mcp",
        json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
    );
    assert_eq!(list["result"]["tools"][0]["name"], "runes_batch");
    drop(s);

    // On any other address the server refuses to start.
    let out = Command::new(env!("CARGO_BIN_EXE_code-runes"))
        .args(["mcp", "--http", "0.0.0.0:0", "--files"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("loopback"));
}

#[test]
fn beyond_loopback_only_with_a_token() {
    for token in [None, Some(""), Some("  \t ")] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_code-runes"));
        cmd.args(["mcp", "--http", "0.0.0.0:0"])
            .env_remove("CODE_RUNES_PACKS")
            .env_remove("CODE_RUNES_AGREEMENT")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        match token {
            Some(t) => cmd.env("CODE_RUNES_HTTP_TOKEN", t),
            None => cmd.env_remove("CODE_RUNES_HTTP_TOKEN"),
        };
        let mut child = cmd.spawn().unwrap();
        let mut line = String::new();
        BufReader::new(child.stderr.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        // A server that did start would never exit on its own.
        if line.contains("http://") {
            let _ = child.kill();
        }
        let status = child.wait().unwrap();
        assert_eq!(status.code(), Some(2), "{token:?}: {line}");
        assert!(line.contains("CODE_RUNES_HTTP_TOKEN"), "{line}");
    }
}

/// Send `raw` as it is, close the sending side if `done`, and read the answer.
fn raw(addr: &str, raw: &str, done: bool) -> (u16, String) {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(raw.as_bytes()).unwrap();
    if done {
        s.shutdown(std::net::Shutdown::Write).unwrap();
    }
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    let status = out
        .split(' ')
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    (status, out)
}

fn alive(addr: &str) {
    assert_eq!(send(addr, "GET", "/", &[], "").0, 200);
}

#[test]
fn a_declared_length_over_the_cap_is_never_read() {
    let s = start(Some("t0k3n"), &[]).unwrap();
    for head in ["GET /", "POST /mcp", "POST /mcp/t0k3n"] {
        for length in ["1048577", "100000000000", "99999999999999999999999999"] {
            for extra in ["", "Expect: 100-continue\r\n"] {
                let req = format!("{head} HTTP/1.1\r\nContent-Length: {length}\r\n{extra}\r\n");
                assert_eq!(raw(&s.addr, &req, true).0, 413, "{req}");
                alive(&s.addr);
            }
        }
    }
}

#[test]
fn chunked_bodies_and_malformed_heads() {
    let s = start(None, &[]).unwrap();
    let chunked = "POST /mcp HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n";
    let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
    let (a, b) = ping.split_at(10);
    let req = format!(
        "{chunked}{:x}\r\n{a}\r\n{:x};x=y\r\n{b}\r\n0\r\nT: v\r\n\r\n",
        a.len(),
        b.len()
    );
    assert_eq!(raw(&s.addr, &req, false).0, 200);
    for size in ["100001", "ffffffffffffffffffffffff"] {
        let req = format!("{chunked}{size}\r\n");
        assert_eq!(raw(&s.addr, &req, true).0, 413, "{size}");
    }
    for bad in [
        "nonsense\r\n\r\n",
        "POST /mcp HTTP/1.1\r\nContent-Length: -1\r\n\r\n",
        "POST /mcp HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nab",
        "POST /mcp HTTP/1.1\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n",
        "POST /mcp HTTP/1.1\r\nContent-Length: 9\r\n\r\nab",
    ] {
        assert_eq!(raw(&s.addr, bad, true).0, 400, "{bad}");
    }
    let long = format!("GET / HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(20_000));
    assert_eq!(raw(&s.addr, &long, false).0, 431);
    let expect = format!(
        "POST /mcp HTTP/1.1\r\nContent-Length: {}\r\nExpect: 100-continue\r\n\r\n{ping}",
        ping.len()
    );
    let (status, out) = raw(&s.addr, &expect, false);
    assert_eq!(status, 100);
    assert!(out.contains("HTTP/1.1 200 OK"), "{out}");
    alive(&s.addr);
}

#[test]
fn a_body_that_never_comes_stalls_nobody() {
    let s = start(Some("t0k3n"), &[]).unwrap();
    // Without the token the answer does not wait for the body.
    let unsent = "HTTP/1.1\r\nContent-Length: 100\r\n\r\n";
    assert_eq!(raw(&s.addr, &format!("POST /mcp {unsent}"), false).0, 401);
    assert_eq!(
        raw(&s.addr, &format!("POST /mcp/no {unsent}"), false).0,
        404
    );
    // With it, the server waits, but serves others meanwhile.
    let started = Instant::now();
    let stalled: Vec<TcpStream> = (0..8)
        .map(|_| {
            let mut c = TcpStream::connect(&s.addr).unwrap();
            c.write_all(format!("POST /mcp/t0k3n {unsent}").as_bytes())
                .unwrap();
            c
        })
        .collect();
    alive(&s.addr);
    assert!(started.elapsed() < Duration::from_secs(5));
    // And gives up on them.
    let mut out = String::new();
    let mut first = &stalled[0];
    first
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    first.read_to_string(&mut out).unwrap();
    assert!(out.starts_with("HTTP/1.1 408"), "{out}");
}

#[test]
fn hostile_orders_are_answered_at_once() {
    let s = start(None, &[]).unwrap();
    let deep = |n: usize| format!("a: {}{}", "[".repeat(n), "]".repeat(n));
    let started = Instant::now();
    for (order, want) in [
        (":[}".to_string(), ""),
        (r#"runes: [ { op: "PLAN" ]"#.to_string(), ""),
        (deep(1024), "no `runes` array"),
        (deep(2000), "brackets"),
        (deep(10_000), "brackets"),
    ] {
        let (err, text) = call(
            &s.addr,
            "/mcp",
            "runes_from_order",
            json!({"caison": order}),
        );
        assert!(err, "{text}");
        assert!(text.contains(want), "{text}");
        alive(&s.addr);
    }
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn a_token_no_url_could_match_is_refused() {
    for token in ["abc/", "ab?c"] {
        let line = start(Some(token), &[]).err().expect("started");
        assert!(line.contains("CODE_RUNES_HTTP_TOKEN"), "{line}");
        assert!(!line.contains(token), "{line}");
    }
}

/// 64 large calls at once, in 2 GiB of address space. Needs util-linux's
/// `prlimit`.
#[cfg(target_os = "linux")]
#[test]
fn many_large_calls_at_once_fit_in_2_gib() {
    let s = start_under(&["prlimit", "--as=2147483648"], Some("t0k3n"), &[]).unwrap();
    // As many messages as a batch takes, each about as long as a body allows.
    let msg = Value::Array(
        (0..64)
            .map(|i| {
                json!({"jsonrpc":"2.0","id":i,"method":"tools/call","params":
                    {"name":"runes_check","arguments":{"stream": worst_stream(2_000)}}})
            })
            .collect(),
    )
    .to_string();
    assert!((500_000..1 << 20).contains(&msg.len()), "{}", msg.len());
    let statuses: Vec<u16> = std::thread::scope(|scope| {
        let calls: Vec<_> = (0..64)
            .map(|_| scope.spawn(|| send(&s.addr, "POST", "/mcp/t0k3n", &[], &msg).0))
            .collect();
        calls.into_iter().map(|c| c.join().unwrap()).collect()
    });
    // Answered, or still waiting at the deadline.
    assert!(
        statuses.iter().all(|s| [200, 503].contains(s)),
        "{statuses:?}"
    );
    assert!(statuses.contains(&200), "{statuses:?}");
    assert!(peak_mib(&s) < 384, "{} MiB", peak_mib(&s));
    let list = rpc(
        &s.addr,
        "/mcp/t0k3n",
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
    );
    assert!(list["result"]["tools"].is_array(), "{list}");
}

/// [`MAX_RUNES`](1000) lines of control characters, which replies escape to
/// several times their length, `len` bytes of them in all.
fn worst_stream(len: usize) -> String {
    format!("[{}]\n", "\u{1}".repeat(len / 1000)).repeat(1000)
}

#[test]
fn every_stream_tool_bounds_its_input() {
    let s = start(None, &[]).unwrap();
    for tool in ["runes_check", "runes_explain", "runes_glyphs"] {
        let (err, text) = call(&s.addr, "/mcp", tool, json!({"stream": "x\n".repeat(1001)}));
        assert!(err && text == "at most 1000 runes per call", "{text}");
        let (err, text) = call(&s.addr, "/mcp", tool, json!({"stream": "x".repeat(65_537)}));
        assert!(err && text.contains("65536 bytes"), "{text}");
        // The largest reply at the caps is far under the response cap.
        let msg = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":
            {"name":tool,"arguments":{"stream": worst_stream(64_000)}}});
        let (status, body) = send(&s.addr, "POST", "/mcp", &[], &msg.to_string());
        assert_eq!(status, 200);
        assert!(body.len() < 1 << 20, "{tool}: {} bytes", body.len());
    }
    let many = format!("[{}0]", "{},".repeat(10_001));
    let (status, body) = send(&s.addr, "POST", "/mcp", &[], &many);
    assert!(status == 400 && body.contains("JSON values"), "{body}");
}

/// The most memory the server has used, in MiB.
#[cfg(target_os = "linux")]
fn peak_mib(s: &Server) -> u64 {
    let status = std::fs::read_to_string(format!("/proc/{}/status", s.child.id())).unwrap();
    let line = status.lines().find(|l| l.starts_with("VmHWM:")).unwrap();
    line.split_whitespace()
        .nth(1)
        .unwrap()
        .parse::<u64>()
        .unwrap()
        / 1024
}

/// 64 clients that never read a large reply: replies are not piled up, and
/// the server still answers.
#[cfg(target_os = "linux")]
#[test]
fn slow_readers_do_not_pile_up_replies() {
    let s = start(Some("t0k3n"), &[]).unwrap();
    let msg = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":
        {"name":"runes_check","arguments":{"stream": worst_stream(2_000)}}});
    // About 3 MB of replies to one request.
    let msg = Value::Array(vec![msg; 60]).to_string();
    let (status, body) = send(&s.addr, "POST", "/mcp/t0k3n", &[], &msg);
    assert_eq!(status, 200);
    assert!(body.len() > 2 << 20, "{} bytes", body.len());
    let one = peak_mib(&s);
    let req = format!(
        "POST /mcp/t0k3n HTTP/1.1\r\nContent-Length: {}\r\n\r\n{msg}",
        msg.len()
    );
    let slow: Vec<TcpStream> = (0..63)
        .map(|_| {
            let mut c = TcpStream::connect(&s.addr).unwrap();
            c.write_all(req.as_bytes()).unwrap();
            c
        })
        .collect();
    let started = Instant::now();
    let (status, _) = send(
        &s.addr,
        "POST",
        "/mcp/t0k3n",
        &[],
        r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#,
    );
    assert!([200, 503].contains(&status), "{status}");
    assert!(started.elapsed() < Duration::from_secs(20));
    // MAX_WORKING replies and their work, not 63.
    let peak = peak_mib(&s);
    assert!(peak < one * 8 + 64, "{peak} MiB, {one} MiB for one");
    drop(slow);
}

#[test]
fn a_long_order_is_refused_before_it_is_parsed() {
    let s = start(None, &[]).unwrap();
    let order = |n: usize| format!("a: x{}", " ".repeat(n - 4));
    let call_msg = |n: usize| {
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":
            {"name":"runes_from_order","arguments":{"caison": order(n)}}})
    };
    let started = Instant::now();
    let (err, text) = call(
        &s.addr,
        "/mcp",
        "runes_from_order",
        json!({"caison": order(200_000)}),
    );
    assert!(err && text.contains("order over"), "{text}");
    let batch = Value::Array(vec![call_msg(20_000), call_msg(20_000)]);
    let (status, body) = send(&s.addr, "POST", "/mcp", &[], &batch.to_string());
    assert!(status == 400 && body.contains("orders over"), "{body}");
    assert!(started.elapsed() < Duration::from_secs(5));
}
