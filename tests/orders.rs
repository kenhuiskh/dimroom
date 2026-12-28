//! One order from the board to a session and back, over the real MCP pipe and the real board address.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_dimroom");

struct Session {
    child: Child,
    input: Option<ChildStdin>,
    lines: Receiver<Value>,
}

impl Session {
    fn open(root: &Path, home: &Path, port: u16, id: &str) -> Self {
        let mut child = Command::new(BIN).args(["mcp", "--port", &port.to_string()]).current_dir(root).env_remove("CLAUDE_PROJECT_DIR").env("CLAUDE_CODE_SESSION_ID", id).env("CLAUDE_CONFIG_DIR", home.join("claude")).env("DIMROOM_HOME", home).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (tx, lines) = channel();
        let out = BufReader::new(child.stdout.take().unwrap());
        // A line that is not JSON would break a real client, so it breaks this one.
        std::thread::spawn(move || out.lines().map_while(Result::ok).for_each(|l| { let _ = tx.send(serde_json::from_str(&l).expect("only JSON on standard output")); }));
        let mut s = Self { input: child.stdin.take(), child, lines };
        s.send(json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } }));
        assert_eq!(s.reply(5).unwrap()["result"]["serverInfo"]["name"], "dimroom");
        s
    }
    fn send(&mut self, v: Value) {
        writeln!(self.input.as_mut().unwrap(), "{v}").unwrap();
    }
    fn call(&mut self, id: u32, tool: &str, args: Value) {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": tool, "arguments": args } }));
    }
    fn reply(&self, seconds: u64) -> Option<Value> {
        self.lines.recv_timeout(Duration::from_secs(seconds)).ok()
    }
    fn text(&self, seconds: u64) -> String {
        self.reply(seconds).expect("an answer")["result"]["content"][0]["text"].as_str().unwrap().to_string()
    }
    fn close(mut self) {
        drop(self.input.take());
        self.child.wait().unwrap();
    }
}

fn http(port: u16, method: &str, path: &str, extra: &str, body: &str) -> (u16, String) {
    // The board moves to another session when the one that shows it ends, which takes a moment.
    let mut s = (0..80).find_map(|_| TcpStream::connect(("127.0.0.1", port)).ok().or_else(|| { std::thread::sleep(Duration::from_millis(100)); None })).expect("a board");
    // In one go: a board that refuses by the head alone closes the line, and a body still on its way would reset it.
    s.write_all(format!("{method} {path} HTTP/1.1\r\nHost: localhost:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n{body}", body.len()).as_bytes()).unwrap();
    let mut bytes = Vec::new();
    s.read_to_end(&mut bytes).unwrap();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    (head[9..12].parse().unwrap(), body.to_string())
}

#[test]
fn an_order_goes_out_and_comes_back() {
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let (root, home) = (tmp.join("orders-app"), tmp.join("orders-home"));
    let _ = std::fs::remove_dir_all(&root);
    for part in ["orders", "captures"] {
        let _ = std::fs::remove_dir_all(home.join(part));
    }
    std::fs::create_dir_all(root.join(".dimroom/flows")).unwrap();

    // An app whose page the "AI" can change.
    let page = Arc::new(Mutex::new(r#"<!doctype html><button id="go">Go</button><p>Same</p>"#.to_string()));
    let app = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", app.local_addr().unwrap());
    let served = page.clone();
    std::thread::spawn(move || for stream in app.incoming() {
        let (mut stream, body) = (stream.unwrap(), served.lock().unwrap().clone());
        std::thread::spawn(move || {
            let _ = stream.read(&mut [0; 8192]);
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        });
    });
    std::fs::write(root.join(".dimroom/dimroom.json"), json!({ "name": "o", "baseUrl": url, "sizes": [{ "id": "s", "name": "S", "width": 320, "height": 480, "scale": 1 }], "variants": [{ "id": "a", "name": "A" }] }).to_string()).unwrap();
    std::fs::write(root.join(".dimroom/flows/f.json"), r#"{ "id": "f", "name": "F", "route": "/", "states": [{ "id": "home", "name": "Home" }] }"#).unwrap();
    let run = |args: &[&str]| assert!(Command::new(BIN).arg("--project").arg(&root).args(args).env("DIMROOM_HOME", &home).status().unwrap().success());
    run(&["setup"]);
    run(&["capture"]);

    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut first = Session::open(&root, &home, port, "first");
    let mut second = Session::open(&root, &home, port, "second");
    for _ in 0..50 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() { break; }
        std::thread::sleep(Duration::from_millis(100));
    }
    let board = || serde_json::from_str::<Value>(&http(port, "GET", "/api/board", "", "").1).unwrap();
    let act = |v: Value| { let (code, text) = http(port, "POST", "/api/orders", "", &v.to_string()); assert_eq!(code, 200, "{text}"); };

    // The capture lists what can be pointed at.
    let shots = board()["capture"].clone();
    let list = http(port, "GET", &format!("/shots/{}/f/home.a.s.json", shots["run"].as_str().unwrap()), "", "").1;
    assert!(list.contains("button#go"), "{list}");

    let add = json!({ "do": "add", "text": "Make it blue", "target": { "flow": "f", "state": "home", "variant": "a", "size": "s", "area": [0.0, 0.0, 0.5, 0.25], "things": ["button#go \"Go\""] } });
    assert_eq!(http(port, "POST", "/api/orders", "Origin: http://evil.example\r\n", &add.to_string()).0, 403, "another web page must not give orders");
    act(add);
    first.call(1, "next_order", json!({}));
    assert!(first.reply(2).is_none(), "a draft stays with the owner");
    assert!(board()["sessions"].as_array().unwrap().iter().any(|s| s["id"] == "first" && s["waiting"] == true));
    act(json!({ "do": "send", "id": 1, "session": null }));
    let text = first.text(5);
    for part in ["ORDER 1", "Make it blue", "160 wide, 120 high", "button#go"] {
        assert!(text.contains(part), "{part} is missing in {text}");
    }

    second.call(1, "finish_order", json!({ "id": 1, "note": "mine" }));
    assert!(second.text(5).contains("another session"));

    // Claude Code's own record of the session, with one answer during the order and one long before it.
    let record = home.join("claude/projects/app");
    std::fs::create_dir_all(&record).unwrap();
    let answer = |id: &str, at: &str| json!({ "timestamp": at, "message": { "id": id, "model": "claude-test", "usage": { "input_tokens": 5, "cache_creation_input_tokens": 1000, "cache_read_input_tokens": 7, "output_tokens": 30 } } }).to_string() + "\n";
    let now = Command::new("date").args(["-u", "+%Y-%m-%dT%H:%M:%S.000Z"]).output().unwrap().stdout;
    std::fs::write(record.join("first.jsonl"), answer("a", "2020-01-01T00:00:00.000Z") + &answer("b", String::from_utf8(now).unwrap().trim())).unwrap();
    let old = page.lock().unwrap().clone();
    *page.lock().unwrap() = old.replace("<button", r#"<button style="background:blue""#);
    first.call(2, "finish_order", json!({ "id": 1, "note": "Blue now", "commits": ["abc"] }));
    assert!(first.text(60).contains("1 look different"));
    let order = board()["orders"][0].clone();
    assert_eq!((&order["status"], &order["changes"][0]["key"]), (&json!("ready"), &json!("f/home/a/s")));
    assert_eq!(order["tokens"], json!([{ "model": "claude-test", "read": 1005, "again": 7, "written": 30 }]));
    let area: Vec<f64> = serde_json::from_value(order["changes"][0]["area"].clone()).unwrap();
    assert!(area[2] < 0.3 && area[3] < 0.2, "only the button changed: {area:?}");
    assert_eq!(http(port, "GET", "/before/1/f/home.a.s.webp", "", "").0, 200);

    // The next round goes to the same session, even while another one waits.
    second.call(2, "next_order", json!({}));
    act(json!({ "do": "redo", "id": 1, "text": "Darker" }));
    assert!(second.reply(2).is_none());
    first.call(3, "next_order", json!({}));
    assert!(first.text(5).contains("owner: Darker"));
    first.close();

    // The same session, opened again, gets the order it had not finished.
    let mut first = Session::open(&root, &home, port, "first");
    first.call(1, "next_order", json!({}));
    assert!(first.text(5).contains("owner: Darker"));
    first.call(2, "finish_order", json!({ "id": 1, "note": "Darker?", "check": "none" }));
    first.text(5);
    act(json!({ "do": "undo", "id": 1 }));
    first.call(3, "next_order", json!({}));
    assert!(first.text(5).contains("git revert"));

    // Nothing was taken back, so the board must not say it was, and the owner's next words must arrive.
    first.call(4, "finish_order", json!({ "id": 1, "note": "Conflict. Keep the size?", "check": "none" }));
    first.text(5);
    assert_eq!((&board()["orders"][0]["status"], &board()["orders"][0]["undo"]), (&json!("ready"), &json!(false)));
    act(json!({ "do": "redo", "id": 1, "text": "Yes, keep the size" }));
    first.call(5, "next_order", json!({}));
    let text = first.text(5);
    assert!(text.contains("owner: Take this change back") && text.contains("owner: Yes, keep the size") && !text.contains("git revert"), "{text}");
    first.call(6, "finish_order", json!({ "id": 1, "note": "Kept", "check": "none" }));
    first.text(5);
    act(json!({ "do": "undo", "id": 1 }));
    first.call(7, "next_order", json!({}));
    assert!(first.text(5).contains("git revert"));
    *page.lock().unwrap() = old;
    first.call(8, "finish_order", json!({ "id": 1, "note": "Back", "commits": ["def"] }));
    assert!(first.text(60).contains("0 look different"));
    act(json!({ "do": "accept", "id": 1 }));
    assert_eq!(board()["orders"][0]["status"], "undone");
    assert_eq!(http(port, "GET", "/before/1/f/home.a.s.webp", "", "").0, 404, "old pictures go once the order is judged");

    // A cancelled wait must not swallow the next order.
    second.send(json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 2 } }));
    std::thread::sleep(Duration::from_millis(300));
    act(json!({ "do": "add", "text": "Next", "target": { "flow": "f", "state": "home", "variant": "a", "size": "s" } }));
    act(json!({ "do": "send", "id": 2, "session": null }));
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(board()["orders"][1]["status"], "sent");

    first.close();
    second.close();
    run(&["clean"]);
    assert!(std::fs::read_dir(home.join("orders")).unwrap().flatten().any(|d| d.path().join("orders.json").is_file()), "clean keeps orders");
}
