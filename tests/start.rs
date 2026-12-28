//! `dimroom` alone, with a stand-in for Claude Code that only writes down how it was called.
use serde_json::Value;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_dimroom");

#[test]
fn one_command_gets_a_new_app_ready() {
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let (root, home, bin) = (tmp.join("start-app"), tmp.join("start-home"), tmp.join("start-bin"));
    for dir in [&root, &bin, &home.join("captures"), &home.join("orders")] {
        let _ = std::fs::remove_dir_all(dir);
    }
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("claude"), "#!/bin/sh\n[ \"$1\" = --version ] && exit\npwd > called\nfor a in \"$@\"; do echo \"$a\" >> called; done\n").unwrap();
    std::fs::set_permissions(bin.join("claude"), std::fs::Permissions::from_mode(0o755)).unwrap();
    for program in ["open", "xdg-open"] {
        std::fs::write(bin.join(program), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(bin.join(program), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let start = |args: &[&str]| {
        assert!(Command::new(BIN).args(args).current_dir(&root).env("PATH", &path).env("DIMROOM_HOME", &home).status().unwrap().success());
        std::fs::read_to_string(root.join("called")).unwrap().lines().map(String::from).collect::<Vec<_>>()
    };

    // A missing tool is named, and the app is left as it was.
    let without = Command::new(BIN).current_dir(&root).env("PATH", "/usr/bin:/bin").env("DIMROOM_HOME", &home).output().unwrap();
    assert!(!without.status.success() && String::from_utf8_lossy(&without.stderr).contains("Claude Code is missing") && !root.join(".dimroom").exists());

    let called = start(&["."]);
    assert_eq!(std::fs::read_dir(root.join(".dimroom/flows")).unwrap().count(), 0, "a new app has an empty map");
    assert!(root.join(".dimroom/dimroom.json").is_file() && !root.join(".mcp.json").exists());
    assert!(called[0].ends_with("start-app"));
    assert_eq!(&called[1..3], ["開工 · Start work", "--mcp-config"]);
    let server = serde_json::from_str::<Value>(&called[3]).unwrap()["mcpServers"]["dimroom"].clone();
    assert_eq!(called.len(), 4, "no tool is allowed in advance");

    // The server it names answers.
    let args: Vec<&str> = server["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
    let mut child = Command::new(server["command"].as_str().unwrap()).args(args).args(["--port", "0"]).env("DIMROOM_HOME", &home).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    writeln!(input, r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{}}}}"#).unwrap();
    let mut line = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(child.stdout.take().unwrap()), &mut line).unwrap();
    drop(input);
    child.wait().unwrap();
    assert!(line.contains("\"name\":\"dimroom\""), "{line}");

    // An app that has dimroom in its own .mcp.json is not given it twice.
    std::fs::write(root.join(".mcp.json"), r#"{"mcpServers":{"dimroom":{"command":"dimroom"}}}"#).unwrap();
    assert_eq!(&start(&["--resume", "abc"])[1..], ["--resume", "abc", "開工 · Start work"]);

    // A project from when dimroom was called showmei comes along, with what is in it.
    let app = tmp.join("start-old-name");
    let _ = std::fs::remove_dir_all(&app);
    std::fs::create_dir_all(app.join(".showmei/flows")).unwrap();
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::copy(root.join(".dimroom/dimroom.json"), app.join(".showmei/showmei.json")).unwrap();
    std::fs::write(app.join(".showmei/flows/f.json"), r#"{ "id": "f", "name": "F", "route": "/", "states": [] }"#).unwrap();
    // The user's own folder, with the pictures and orders.
    let user = tmp.join("start-old-user");
    let _ = std::fs::remove_dir_all(&user);
    std::fs::create_dir_all(user.join(".showmei/orders")).unwrap();
    std::fs::write(user.join(".showmei/orders/kept"), "x").unwrap();
    for _ in 0..2 {
        assert!(Command::new(BIN).arg("doctor").current_dir(app.join("src")).env_remove("DIMROOM_HOME").env("HOME", &user).status().unwrap().success());
    }
    assert!(app.join(".dimroom/dimroom.json").is_file() && app.join(".dimroom/flows/f.json").is_file() && !app.join(".showmei").exists());
    assert!(user.join(".dimroom/orders/kept").is_file() && !user.join(".showmei").exists());

    // Nothing keeps waiting for a session that has ended, even one that ended at once.
    let gone = Command::new(BIN).arg("--project").arg(&root).args(["open", "--session", "1"]).env("DIMROOM_HOME", &home).status().unwrap();
    assert!(gone.success());

    // The browser opens when the board is there, and not before.
    assert!(!root.join("opened").exists());
    for program in ["open", "xdg-open"] {
        std::fs::write(bin.join(program), format!("#!/bin/sh\necho \"$1\" >> '{}'\n", root.join("opened").display())).unwrap();
        std::fs::set_permissions(bin.join(program), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::write(bin.join("claude"), format!("#!/bin/sh\n[ \"$1\" = --version ] && exit\necho x > called\n'{BIN}' serve & sleep 3; kill $!\n")).unwrap();
    start(&[]);
    let opened = std::fs::read_to_string(root.join("opened")).expect("the browser opened");
    assert!(opened.starts_with("http://localhost:4") && opened.lines().count() == 1, "{opened}");
}
