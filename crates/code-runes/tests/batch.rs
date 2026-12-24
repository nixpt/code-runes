//! End-to-end tests of the executor and the MCP handler on a fixture tree.

use std::fs;
use std::path::PathBuf;

use code_runes::mcp::handle;
use code_runes::{run_stream, Config, Status};
use serde_json::json;

fn fixture(name: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(root.join("target")).unwrap();
    fs::create_dir_all(root.join(".git")).unwrap();
    fs::write(
        root.join("src/lib.rs"),
        "pub struct Engine;\n\nimpl Engine {\n    pub fn start(&self) {}\n}\n\npub fn helper() -> u8 {\n    Engine.start();\n    7\n}\n",
    )
    .unwrap();
    fs::write(
        root.join("src/app.py"),
        "class Shop:\n    def open(self):\n        return helper()\n",
    )
    .unwrap();
    fs::write(root.join("target/junk.rs"), "pub fn helper() {}\n").unwrap();
    fs::write(root.join(".git/config"), "helper\n").unwrap();
    root
}

#[test]
fn one_stream_does_many_lookups() {
    let root = fixture("many");
    let cfg = Config::new(&root);
    let stream = "[READ:span0=src/lib.rs#3-5:span1=src/app.py]\n\
                  [DEF:symbol=helper]\n\
                  [REFS:symbol=Engine]\n\
                  [GREP:pattern=def%20open:glob=*.py]\n\
                  [LIST:glob=*.{rs,py}]\n\
                  [OUTLINE:path0=src/lib.rs:path1=src/app.py]";
    let r = run_stream(&cfg, stream);
    assert_eq!(r.len(), 6);
    assert!(r.iter().all(|x| x.status == Status::Ok), "{r:#?}");
    assert!(r[0].body.contains("3\timpl Engine {"));
    assert!(r[0].body.contains("1\tclass Shop:"));
    // DEF skips target/ and hidden dirs.
    assert_eq!(r[1].body.trim(), "src/lib.rs:7: pub fn helper() -> u8 {");
    assert_eq!(r[2].body.lines().count(), 3);
    assert!(r[3].body.contains("src/app.py:2:"));
    assert_eq!(r[4].body, "src/app.py\nsrc/lib.rs\n");
    assert!(r[5].body.contains("1\tpub struct Engine;"));
    assert!(r[5].body.contains("2\tdef open(self):"));
}

#[test]
fn writes_shell_and_escapes_are_refused() {
    let root = fixture("refuse");
    let cfg = Config::new(&root);
    let r = run_stream(
        &cfg,
        "[EDIT:span=src/lib.rs#1-1:action=delete]\n[TEST:runner=cargo:target0=x]\n[READ:span0=../../etc/passwd]\n[READ:span0=nope.rs]\n[NOT A RUNE]",
    );
    assert_eq!(r[0].status, Status::NotRun);
    assert_eq!(r[1].status, Status::NotRun);
    assert_eq!(r[2].status, Status::Error);
    assert!(r[3].body.contains("not found"));
    assert_eq!(r[4].status, Status::Error);
    // The file is untouched.
    assert!(fs::read_to_string(root.join("src/lib.rs"))
        .unwrap()
        .starts_with("pub struct Engine;"));
}

#[cfg(unix)]
#[test]
fn symlinks_cannot_escape_the_root() {
    let root = fixture("symlink");
    let outside = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("outside-secret.txt");
    fs::write(&outside, "secret\n").unwrap();
    std::os::unix::fs::symlink(&outside, root.join("src/link.txt")).unwrap();
    let r = run_stream(&Config::new(&root), "[READ:span0=src/link.txt]");
    assert_eq!(r[0].status, Status::Ok);
    assert!(r[0].body.contains("outside the working root"));
    assert!(!r[0].body.contains("secret\n1"));
}

#[test]
fn mcp_lists_and_calls_tools() {
    let root = fixture("mcp");
    let cfg = Config::new(&root);
    let init = handle(&cfg, &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}})).unwrap();
    assert_eq!(init["result"]["serverInfo"]["name"], "code-runes");
    assert!(handle(
        &cfg,
        &json!({"jsonrpc":"2.0","method":"notifications/initialized"})
    )
    .is_none());
    let list = handle(&cfg, &json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).unwrap();
    let names: Vec<_> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        names,
        [
            "runes_batch",
            "runes_check",
            "runes_spec",
            "runes_from_order",
            "runes_explain",
            "runes_glyphs",
            "runes_guide"
        ]
    );
    // Tool descriptions never ask for emoji: they are pure ASCII.
    for t in list["result"]["tools"].as_array().unwrap() {
        assert!(t["description"].as_str().unwrap().is_ascii());
    }
    let call = handle(&cfg, &json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"runes_batch","arguments":{"stream":"[DEF:symbol=Engine:kind=struct]"}}})).unwrap();
    let text = call["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("src/lib.rs:1: pub struct Engine;"), "{text}");
    let check = handle(&cfg, &json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"runes_check","arguments":{"stream":"[PLAN:step0=a:goal=b]"}}})).unwrap();
    assert_eq!(check["result"]["isError"], true);
    // Economy: notes never fail a check; only an explicit max_runes does.
    let two = "[ASK:question=a]\n[ASK:question=a]";
    let noted = handle(&cfg, &json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"runes_check","arguments":{"stream":two}}})).unwrap();
    assert_eq!(noted["result"]["isError"], false);
    let text = noted["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("note: rune 2: same rune as rune 1"), "{text}");
    let over = handle(&cfg, &json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"runes_check","arguments":{"stream":two,"max_runes":1}}})).unwrap();
    assert_eq!(over["result"]["isError"], true);
    let text = over["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("note: stream: 2 runes, over the budget of 1"),
        "{text}"
    );
    let bad = handle(&cfg, &json!({"jsonrpc":"2.0","id":5,"method":"nope"})).unwrap();
    assert_eq!(bad["error"]["code"], -32601);
}
