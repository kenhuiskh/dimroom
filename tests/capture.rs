//! Captures a small plain-HTML app from start to finish. Needs Node and Playwright's Chromium.
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// Serves the example's one page and returns its address.
fn app() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            std::thread::spawn(move || {
                let _ = stream.read(&mut [0; 8192]);
                let body = include_str!("../examples/hello/index.html");
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    url
}

/// A project of its own, with its own SHOWMEI_HOME, so a test never touches real captures.
fn project(name: &str, states: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join(".showmei/flows")).unwrap();
    std::fs::write(root.join(".showmei/showmei.json"), r#"{ "name": "t", "baseUrl": "http://localhost:1", "stepTimeoutMs": 4000,
      "sizes": [{ "id": "s", "name": "S", "width": 320, "height": 480, "scale": 1 }],
      "variants": [{ "id": "a", "name": "A" }, { "id": "b", "name": "B", "session": "echo who=wah" }] }"#).unwrap();
    std::fs::write(root.join(".showmei/flows/f.json"), format!(r#"{{ "id": "f", "name": "F", "route": "/", "states": [{states}] }}"#)).unwrap();
    root
}

fn showmei(root: &Path, args: &[&str]) -> (Output, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_showmei")).arg("--project").arg(root).args(args).env("SHOWMEI_HOME", home()).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out, text)
}

/// Kept between runs, so the worker's packages are installed once.
fn home() -> PathBuf {
    static READY: std::sync::Once = std::sync::Once::new();
    let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join("home");
    READY.call_once(|| assert!(Command::new(env!("CARGO_BIN_EXE_showmei")).arg("setup").env("SHOWMEI_HOME", &home).status().unwrap().success()));
    home
}

fn manifest(root: &Path) -> (PathBuf, serde_json::Value) {
    let find = |dir: &Path| std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).collect::<Vec<_>>();
    // Each test's project has its own folder, named from its path: find the one that lists this test's marker state.
    let marker = format!("f/{}/a/s", root.file_name().unwrap().to_str().unwrap());
    find(&home().join("captures")).into_iter().filter_map(|d| Some((d.clone(), serde_json::from_slice::<serde_json::Value>(&std::fs::read(d.join("current.json")).ok()?).ok()?))).find(|(_, m)| m["shots"].get(&marker).is_some()).expect("a capture")
}

#[test]
fn plays_a_flow_once_and_goes_on_after_a_broken_state() {
    let root = project("plays", r##"
      { "id": "plays", "name": "Home" },
      { "id": "dialog", "name": "Dialog", "from": "plays", "steps": [{ "click": "#order" }, { "waitFor": "dialog[open]" }], "back": [{ "press": "Escape" }] },
      { "id": "next", "name": "Next", "from": "plays", "steps": [{ "click": "#next" }] },
      { "id": "broken", "name": "Broken", "steps": [{ "click": "#missing" }] },
      { "id": "child", "name": "Child", "from": "broken" },
      { "id": "last", "name": "Last", "steps": [{ "waitFor": "#order" }] }"##);
    let (out, text) = showmei(&root, &["capture", "--url", &app()]);
    assert!(!out.status.success(), "a broken state must fail the command");
    assert!(text.contains("Captured 8 of 12"), "{text}");
    let (dir, m) = manifest(&root);
    let shot = |state: &str, v: &str| &m["shots"][format!("f/{state}/{v}/s")];
    let bytes = |state: &str, v: &str| std::fs::read(dir.join(m["run"].as_str().unwrap()).join(shot(state, v)["file"].as_str().unwrap())).unwrap();
    assert!(shot("broken", "a")["problem"].as_str().unwrap().contains("#missing"));
    assert!(shot("child", "a")["problem"].as_str().unwrap().contains("broken"));
    // The dialog closed again, the click after it worked, and signing in changed the page.
    assert_ne!(bytes("plays", "a"), bytes("dialog", "a"));
    assert_ne!(bytes("next", "a"), bytes("plays", "a"));
    assert_eq!(bytes("last", "a"), bytes("plays", "a"));
    assert_ne!(bytes("plays", "a"), bytes("plays", "b"));
}

#[test]
fn a_stopped_app_keeps_the_last_capture() {
    let root = project("keeps", r#"{ "id": "keeps", "name": "Home" }"#);
    assert!(showmei(&root, &["capture", "--url", &app()]).0.status.success());
    let before = manifest(&root).1;
    let (out, text) = showmei(&root, &["capture"]);
    assert!(!out.status.success() && text.contains("Start the app first"), "{text}");
    let (dir, after) = manifest(&root);
    assert_eq!(before, after);
    assert_eq!(std::fs::read_dir(dir).unwrap().count(), 2, "one run and current.json");
}

fn flow(root: &Path, id: &str, states: &str) {
    std::fs::write(root.join(format!(".showmei/flows/{id}.json")), format!(r#"{{ "id": "{id}", "name": "{id}", "route": "/", "states": [{states}] }}"#)).unwrap();
}

/// Every picture the manifest names, by key.
fn pictures(root: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    let (dir, m) = manifest(root);
    let run = dir.join(m["run"].as_str().unwrap());
    m["shots"].as_object().unwrap().iter().map(|(k, s)| (k.clone(), std::fs::read(run.join(s["file"].as_str().expect("captured"))).unwrap_or_else(|e| panic!("{k}: {e}")))).collect()
}

#[test]
fn two_captures_at_once_keep_all_pictures() {
    let root = project("together", r#"{ "id": "together", "name": "Home" }"#);
    let many: Vec<_> = (0..6).map(|i| format!(r#"{{ "id": "s{i}", "name": "S" }}"#)).collect();
    flow(&root, "g", &many.join(","));
    let url = app();
    assert!(showmei(&root, &["capture", "--url", &url]).0.status.success());
    std::thread::scope(|s| for f in ["g", "f"] {
        let (root, url) = (&root, &url);
        s.spawn(move || { let (out, text) = showmei(root, &["capture", "--flow", f, "--url", url]); assert!(out.status.success(), "{text}"); });
    });
    assert_eq!(pictures(&root).len(), 14);
}

#[test]
fn a_long_page_is_photographed_to_its_end() {
    let page = r#"<!doctype html><style>body{margin:0}</style><h1>Top</h1><div style="height:1500px"></div><button id="low">Far below</button>"#;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || for stream in listener.incoming() {
        let mut stream = stream.unwrap();
        std::thread::spawn(move || { let _ = stream.read(&mut [0; 8192]); let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len()); });
    });
    let root = project("long", r#"{ "id": "long", "name": "Home", "whole": true }, { "id": "window", "name": "Window" }"#);
    let config = root.join(".showmei/showmei.json");
    std::fs::write(&config, std::fs::read_to_string(&config).unwrap().replace(r#""scale": 1"#, r#""scale": 2"#)).unwrap();
    assert!(showmei(&root, &["capture", "--url", &url]).0.status.success());
    let (dir, m) = manifest(&root);
    let window = &m["shots"]["f/window/a/s"];
    assert!(window["below"] == true && window.get("height").is_none(), "{window}");
    let shot = &m["shots"]["f/long/a/s"];
    let height = shot["height"].as_u64().unwrap();
    assert!((1500..1700).contains(&height), "{height}");
    let file = dir.join(m["run"].as_str().unwrap()).join(shot["file"].as_str().unwrap());
    let pixels = |file: &Path| image_webp::WebPDecoder::new(std::io::Cursor::new(std::fs::read(file).unwrap())).unwrap().dimensions();
    assert_eq!(pixels(&file), (640, height as u32 * 2), "two pixels for each CSS pixel");
    assert_eq!(pixels(&file.with_file_name("window.a.s.webp")), (640, 960));
    let things: serde_json::Value = serde_json::from_slice(&std::fs::read(file.with_extension("json")).unwrap()).unwrap();
    let low = things.as_array().unwrap().iter().find(|t| t["name"] == "button#low").expect("the button far below is listed");
    assert!(low["at"][1].as_f64().unwrap() > 0.9);
}
