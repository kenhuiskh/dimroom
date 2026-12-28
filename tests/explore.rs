//! Finds the way through an app and saves it, as Claude does, then updates the map by an order and puts it back.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_dimroom");

struct Session { child: Child, input: Option<ChildStdin>, output: BufReader<ChildStdout> }

impl Session {
    fn call(&mut self, tool: &str, args: Value) -> (String, Value) {
        writeln!(self.input.as_mut().unwrap(), "{}", json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": tool, "arguments": args } })).unwrap();
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        (v["result"]["content"][0]["text"].as_str().unwrap().to_string(), v["result"].clone())
    }
    fn explore(&mut self, args: Value) -> String {
        self.call("explore", args).0
    }
}

#[test]
fn a_way_is_found_saved_and_put_back() {
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let (root, home) = (tmp.join("explore-app"), tmp.join("explore-home"));
    for dir in [&root, &home.join("orders"), &home.join("captures")] {
        let _ = std::fs::remove_dir_all(dir);
    }
    std::fs::create_dir_all(root.join(".dimroom/flows")).unwrap();
    // The next step appears late, so a capture that does not wait would photograph the page too early.
    let page = r#"<!doctype html><button id="go">開始</button><script>go.onclick = () => { go.remove(); setTimeout(() => { document.body.innerHTML = '<h1 data-testid="ask">Question</h1><button data-testid="answer">A</button><button data-testid="answer">B</button>'; document.querySelectorAll("button")[1].onclick = () => document.body.innerHTML = '<style>@media(min-width:600px){#small{display:none}}</style><button id="small">More</button><p id="done">Right</p>'; }, 600); };</script>"#;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || for stream in listener.incoming() {
        let mut stream = stream.unwrap();
        std::thread::spawn(move || { let _ = stream.read(&mut [0; 8192]); let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len()); });
    });
    std::fs::write(root.join(".dimroom/dimroom.json"), json!({ "name": "e", "baseUrl": url, "stepTimeoutMs": 6000, "sizes": [{ "id": "s", "name": "S", "width": 320, "height": 480, "scale": 1 }, { "id": "wide", "name": "Wide", "width": 900, "height": 600, "scale": 1 }], "variants": [{ "id": "a", "name": "A" }] }).to_string()).unwrap();
    let old = r#"{ "id": "old", "name": "Old", "route": "/", "states": [{ "id": "home", "name": "Home" }] }"#;
    std::fs::write(root.join(".dimroom/flows/old.json"), old).unwrap();
    for command in ["setup", "capture"] {
        assert!(Command::new(BIN).arg("--project").arg(&root).arg(command).env("DIMROOM_HOME", &home).status().unwrap().success());
    }
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut child = Command::new(BIN).arg("--project").arg(&root).args(["mcp", "--port", &port.to_string()]).env("DIMROOM_HOME", &home).env("CLAUDE_CODE_SESSION_ID", "s").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut s = Session { input: child.stdin.take(), output: BufReader::new(child.stdout.take().unwrap()), child };

    let act = |body: Value| -> u16 {
        let body = body.to_string();
        let mut c = (0..50).find_map(|_| std::net::TcpStream::connect(("127.0.0.1", port)).ok().or_else(|| { std::thread::sleep(std::time::Duration::from_millis(100)); None })).unwrap();
        write!(c, "POST /api/orders HTTP/1.1\r\nHost: localhost:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        let mut text = String::new();
        c.read_to_string(&mut text).unwrap();
        text[9..12].parse().unwrap()
    };
    assert_eq!(act(json!({ "do": "map", "text": "Add the quiz" })), 200);
    assert_eq!(act(json!({ "do": "map", "text": "again" })), 409, "one map order at a time");
    let order = s.call("next_order", json!({})).0;
    for part in ["BRING THE MAP UP TO DATE", "Add the quiz", "old \"Old\"", "Kinds of screen", "a cheaper model than your own"] {
        assert!(order.contains(part), "{part} is missing in {order}");
    }

    assert!(s.explore(json!({ "do": "step", "steps": [{ "click": "#go" }] })).contains("Begin with open"));
    let (text, all) = s.call("explore", json!({ "do": "open", "route": "/" }));
    assert!(text.contains("#go  button \"開始\"") && all["content"][1]["type"] == "image", "{text}");
    s.explore(json!({ "do": "keep", "id": "start", "name": "Start" }));
    let text = s.explore(json!({ "do": "step", "steps": [{ "click": "#go" }, { "click": "#missing" }] }));
    assert!(text.contains("PROBLEM after 1 steps") && text.contains(r#"[data-testid="answer"] >> nth=1  button "B", new"#), "{text}");
    let text = s.explore(json!({ "do": "keep", "id": "question", "name": "Question", "chapter": "The question" }));
    assert!(text.contains(r##"{"click":"#go"},{"waitFor":"[data-testid=\"ask\"]"}"##), "the failed step is left out, and a wait is added: {text}");
    assert!(s.explore(json!({ "do": "step", "id": "right", "name": "Right", "steps": [{ "click": "[data-testid=\"answer\"] >> nth=1" }] })).contains("Kept \"right\" after \"question\""));
    assert!(s.explore(json!({ "do": "save", "id": "old", "name": "X" })).contains("already a flow"));
    // The wait added after the last step is for a button that only the small window has.
    let text = s.explore(json!({ "do": "save", "id": "quiz", "name": "Quiz", "group": "Play", "summary": "Answer one question", "cover": "question" }));
    assert!(text.contains("photographed 6 of 6"), "{text}");
    let saved = std::fs::read_to_string(root.join(".dimroom/flows/quiz.json")).unwrap();
    assert!(!saved.contains("#small") && saved.contains("ask") && saved.contains("\"chapter\": \"The question\"") && saved.contains("\"cover\": \"question\""), "{saved}");

    // An existing flow opens at a kept screen, and a broken way leaves off where it broke.
    assert!(s.explore(json!({ "do": "open", "flow": "quiz" })).contains("#go"));
    assert!(s.explore(json!({ "do": "goto", "id": "question" })).contains("You are at \"question\""));
    let file = root.join(".dimroom/flows/quiz.json");
    let good = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, good.replace("nth=1", "nth=7")).unwrap();
    s.explore(json!({ "do": "open", "flow": "quiz" }));
    let text = s.explore(json!({ "do": "goto", "id": "right" }));
    assert!(text.contains("broken") && text.contains("after \"question\""), "{text}");
    s.explore(json!({ "do": "step", "steps": [{ "click": "[data-testid=\"answer\"] >> nth=1" }] }));
    s.explore(json!({ "do": "keep", "id": "right", "name": "Right" }));
    assert!(s.explore(json!({ "do": "save" })).contains("photographed 6 of 6"));
    assert!(std::fs::read_to_string(&file).unwrap().contains("nth=1"));

    assert!(std::fs::read_to_string(&file).unwrap().contains("The question"), "a repaired flow keeps its chapters");

    std::fs::remove_file(root.join(".dimroom/flows/old.json")).unwrap();
    let text = s.call("finish_order", json!({ "id": 1, "note": "Added the quiz" })).0;
    assert!(text.contains("3 new screens, and 1 left"), "{text}");
    // The owner prefers the old map: the files and the picture are back, without Claude.
    assert_eq!(act(json!({ "do": "undo", "id": 1 })), 200);
    assert!(!file.exists());
    assert_eq!(std::fs::read_to_string(root.join(".dimroom/flows/old.json")).unwrap(), old);
    let captures = std::fs::read_dir(home.join("captures")).unwrap().flatten().map(|e| e.path()).find(|p| p.is_dir()).unwrap();
    let m: Value = serde_json::from_slice(&std::fs::read(captures.join("current.json")).unwrap()).unwrap();
    assert!(captures.join(m["run"].as_str().unwrap()).join(m["shots"]["old/home/a/s"]["file"].as_str().unwrap()).is_file());

    // An order about names takes names only.
    assert_eq!(act(json!({ "do": "map", "text": "Tidy", "tidy": true, "language": "yue" })), 200);
    let order = s.call("next_order", json!({})).0;
    assert!(order.contains("TIDY THE NAMES") && order.contains("Hong Kong Cantonese") && order.contains("Do not use explore"), "{order}");
    let old_file = root.join(".dimroom/flows/old.json");
    std::fs::write(&old_file, old.replace("\"route\": \"/\"", "\"route\": \"/x\"")).unwrap();
    let text = s.call("finish_order", json!({ "id": 2, "note": "Done" })).0;
    assert!(text.contains("only about names") && text.contains("old"), "{text}");
    std::fs::write(&old_file, old.replace("\"name\": \"Home\"", "\"name\": \"開頭\", \"chapter\": \"入門\"")).unwrap();
    let text = s.call("finish_order", json!({ "id": 2, "note": "Done" })).0;
    assert!(text.contains("0 new screens, and 0 left"), "{text}");

    drop(s.input.take());
    s.child.wait().unwrap();
}
