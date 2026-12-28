//! Each app has its own board, and two sessions of one app share it.
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// Asks a port which app it shows. Empty when nothing answers.
fn root_at(port: u16) -> String {
    let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) else { return String::new() };
    let _ = write!(s, "GET /api/root HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n\r\n");
    let mut text = String::new();
    let _ = s.read_to_string(&mut text);
    text.split_once("\r\n\r\n").map(|(_, body)| body.to_string()).unwrap_or_default()
}

fn wait_for(port: u16, app: &Path) {
    for _ in 0..80 {
        if root_at(port) == app.display().to_string() { return }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("port {port} shows \"{}\", not {}", root_at(port), app.display());
}

#[test]
fn two_apps_have_two_boards() {
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let home = tmp.join("boards-home");
    let run = |app: &Path, args: &[&str]| -> Child {
        Command::new(env!("CARGO_BIN_EXE_showmei")).arg("--project").arg(app).args(args).env("SHOWMEI_HOME", &home).env("CLAUDE_CODE_SESSION_ID", args[0]).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap()
    };
    let apps = ["boards-one", "boards-two"].map(|n| tmp.join(n));
    for app in &apps {
        let _ = std::fs::remove_dir_all(app);
        std::fs::create_dir_all(app).unwrap();
        assert!(run(app, &["init"]).wait().unwrap().success());
    }
    // Three free ports in a row, below the ones the system gives out.
    let first = 20_000 + (std::process::id() % 20_000) as u16;
    let port = (first..first + 500).step_by(3).find(|p| (0..3).all(|i| TcpListener::bind(("127.0.0.1", p + i)).is_ok())).unwrap();
    let args = ["mcp", "--port", &port.to_string()];
    let mut one = run(&apps[0], &args);
    wait_for(port, &apps[0]);
    let mut two = run(&apps[1], &args);
    wait_for(port + 1, &apps[1]);
    // A second session of the first app does not open a third board, and takes over when the first ends.
    let mut again = run(&apps[0], &args);
    std::thread::sleep(Duration::from_millis(1000));
    assert_eq!(root_at(port + 2), "");
    drop(one.stdin.take());
    one.wait().unwrap();
    wait_for(port, &apps[0]);
    for mut c in [two.stdin.take().map(|_| two), again.stdin.take().map(|_| again)].into_iter().flatten() {
        c.wait().unwrap();
    }
}
