//! The fitting room: screens are frozen, looks are kept, and a chosen look goes out as an order with pictures of how it must be.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_dimroom");
const PAGE: &str = r#"<!doctype html><link rel="stylesheet" href="/s.css"><script>window.ran = 1</script><h1>Shop</h1><button id="go" onclick="document.querySelector('dialog').showModal()">Buy</button><dialog><p>Sure?</p></dialog>"#;

fn http(port: u16, method: &str, path: &str, extra: &str, body: &str) -> (u16, String, String) {
    let mut s = (0..80).find_map(|_| TcpStream::connect(("127.0.0.1", port)).ok().or_else(|| { std::thread::sleep(Duration::from_millis(100)); None })).expect("a board");
    s.write_all(format!("{method} {path} HTTP/1.1\r\nHost: localhost:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n{body}", body.len()).as_bytes()).unwrap();
    let mut bytes = Vec::new();
    s.read_to_end(&mut bytes).unwrap();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    (head[9..12].parse().unwrap(), head.to_lowercase(), body.to_string())
}

#[test]
fn a_look_is_tried_kept_and_ordered() {
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let (root, home) = (tmp.join("fit-app"), tmp.join("fit-home"));
    let _ = std::fs::remove_dir_all(&root);
    for part in ["orders", "captures", "fittings"] {
        let _ = std::fs::remove_dir_all(home.join(part));
    }
    std::fs::create_dir_all(root.join(".dimroom/flows")).unwrap();

    let colour = Arc::new(Mutex::new("#006e64"));
    let app = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", app.local_addr().unwrap());
    let now = colour.clone();
    std::thread::spawn(move || for stream in app.incoming() {
        let (mut stream, c) = (stream.unwrap(), *now.lock().unwrap());
        std::thread::spawn(move || {
            let mut head = [0; 8192];
            let n = stream.read(&mut head).unwrap_or(0);
            let (kind, body) = if head[..n].starts_with(b"GET /s.css") { ("text/css", format!(":root{{--main:{c}}} body{{margin:0;background:#f8f6eb;color:#133d3e}} button{{background:var(--main);color:#fff;border:0;width:300px;height:200px}} dialog::backdrop{{background:#0008}}")) } else { ("text/html", PAGE.into()) };
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        });
    });
    std::fs::write(root.join(".dimroom/dimroom.json"), json!({ "name": "o", "baseUrl": url, "sizes": [{ "id": "s", "name": "S", "width": 320, "height": 480, "scale": 1 }], "variants": [{ "id": "a", "name": "A" }] }).to_string()).unwrap();
    std::fs::write(root.join(".dimroom/flows/f.json"), r##"{ "id": "f", "name": "F", "route": "/", "states": [{ "id": "home", "name": "Home" }, { "id": "sure", "name": "Sure", "from": "home", "steps": [{ "click": "#go" }] }, { "id": "lost", "name": "Lost", "steps": [{ "click": "#nowhere" }] }] }"##).unwrap();
    std::fs::write(root.join(".dimroom/dimroom.json"), std::fs::read_to_string(root.join(".dimroom/dimroom.json")).unwrap().replace("\"name\":\"o\"", "\"name\":\"o\",\"stepTimeoutMs\":1500")).unwrap();
    assert!(Command::new(BIN).arg("--project").arg(&root).arg("setup").env("DIMROOM_HOME", &home).status().unwrap().success());

    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut ai = Command::new(BIN).args(["mcp", "--port", &port.to_string()]).current_dir(&root).env_remove("CLAUDE_PROJECT_DIR").env("CLAUDE_CODE_SESSION_ID", "fit").env("CLAUDE_CONFIG_DIR", home.join("claude")).env("DIMROOM_HOME", &home).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = ai.stdin.take().unwrap();
    let mut lines = BufReader::new(ai.stdout.take().unwrap()).lines();
    let mut call = |tool: &str, args: Value| -> Value {
        writeln!(input, "{}", json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": tool, "arguments": args } })).unwrap();
        serde_json::from_str::<Value>(&lines.next().unwrap().unwrap()).unwrap()["result"]["content"].clone()
    };
    let board = || serde_json::from_str::<Value>(&http(port, "GET", "/api/board", "", "").2).unwrap();
    let act = |v: Value| http(port, "POST", "/api/fittings", "", &v.to_string());
    let done = |v: Value| { let (code, _, text) = act(v); assert_eq!(code, 200, "{text}"); serde_json::from_str::<Value>(&text).unwrap()["id"].clone() };

    let make = json!({ "do": "make", "screens": ["f/home/a/s", "f/sure/a/s"] });
    assert_eq!(http(port, "POST", "/api/fittings", "Origin: http://evil.example\r\n", &make.to_string()).0, 403);
    assert_eq!(done(make), 1);
    let screens = board()["fittings"][0]["screens"].clone();
    for s in screens.as_array().unwrap() {
        assert!(s["alike"].as_f64().unwrap() > 0.99, "a frozen page looks like the app, the open dialog too: {screens}");
    }
    let (code, head, html) = http(port, "GET", "/fitting/1/f.sure.a.s.html", "", "");
    assert!(code == 200 && head.contains("text/plain") && head.contains("nosniff") && head.contains("sandbox"), "it must not run at the board's address: {head}");
    assert!(html.contains("--main:#006e64") && html.contains("data-dimroom-modal") && !html.contains("window.ran") && !html.contains("onclick"), "{html}");
    assert_eq!(http(port, "GET", "/fitting/1/..%2Ffittings.json", "", "").0, 404);

    // A screen that is not reached says why, and leaves nothing behind.
    let (code, _, why) = act(json!({ "do": "make", "screens": ["f/lost/a/s"] }));
    assert!(code == 409 && why.contains("#nowhere"), "{why}");
    assert_eq!(act(json!({ "do": "make", "screens": [] })).0, 409);
    let slug = std::fs::read_dir(home.join("fittings")).unwrap().flatten().next().unwrap().path();
    assert!(!std::fs::read_dir(slug).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("half")));

    // The history only grows, and the same colours are the same look.
    let (first, blue) = (json!({ "ground": "#f8f6eb", "c1": "#006e64" }), json!({ "ground": "#f8f6eb", "c1": "#1f4b99" }));
    assert_eq!(done(json!({ "do": "keep", "id": 1, "parent": null, "colours": first })), 1);
    assert_eq!(done(json!({ "do": "keep", "id": 1, "parent": 1, "colours": blue })), 2);
    assert_eq!(done(json!({ "do": "keep", "id": 1, "parent": 2, "colours": first })), 1);
    assert_eq!(act(json!({ "do": "keep", "id": 1, "parent": 1, "colours": { "c1": "red;}" } })).0, 409);

    assert!(Command::new(BIN).arg("--project").arg(&root).args(["capture"]).env("DIMROOM_HOME", &home).stdout(Stdio::null()).status().is_ok());
    let page = |k: &str| http(port, "GET", &format!("/fitting/1/{k}.html"), "", "").2.replace("#006e64", "#1f4b99");
    let order = json!({ "do": "wear", "id": 1, "look": 2, "text": "This one", "session": null, "swaps": [{ "from": "#006e64", "to": "#1f4b99", "names": ["--main"] }], "pages": { "f/home/a/s": page("f.home.a.s"), "f/sure/a/s": page("f.sure.a.s") } });
    assert_eq!(done(order), 1);
    let got = call("next_order", json!({}));
    let text = got[0]["text"].as_str().unwrap();
    for part in ["NEW LOOK", "This one", "#006e64 -> #1f4b99  (--main)", "f/sure/a/s: "] {
        assert!(text.contains(part), "{part} is missing in {text}");
    }
    assert_eq!(got[1]["mimeType"], "image/webp");
    assert_eq!(http(port, "GET", "/wanted/1/f.home.a.s.webp", "", "").0, 200);

    // Nothing done yet: the button is 39% of the picture and has the wrong colour. The report must say so.
    let part = |k: &str| board()["orders"][0]["wear"]["alike"][k].as_f64().unwrap();
    call("finish_order", json!({ "id": 1, "note": "Done?" }));
    assert!(part("f/home/a/s") < 0.7, "{}", part("f/home/a/s"));
    assert_eq!(http(port, "POST", "/api/orders", "", &json!({ "do": "redo", "id": 1, "text": "Not yet" }).to_string()).0, 200);
    *colour.lock().unwrap() = "#1f4b99";
    call("next_order", json!({}));
    call("finish_order", json!({ "id": 1, "note": "Blue", "commits": ["abc"] }));
    assert!(part("f/home/a/s") > 0.99 && part("f/sure/a/s") > 0.99, "{}", board()["orders"][0]["wear"]);
    assert_eq!(board()["orders"][0]["checked"], "all");

    // The order lives on without the fitting, and its pictures go when it is accepted.
    act(json!({ "do": "delete", "id": 1 }));
    assert_eq!((board()["fittings"].as_array().unwrap().len(), http(port, "GET", "/fitting/1/f.home.a.s.html", "", "").0), (0, 404));
    http(port, "POST", "/api/orders", "", &json!({ "do": "accept", "id": 1 }).to_string());
    assert_eq!(http(port, "GET", "/wanted/1/f.home.a.s.webp", "", "").0, 404);
    drop(input);
    ai.wait().unwrap();
}
