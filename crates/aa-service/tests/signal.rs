//! Tests of stopping the program with a signal, as a service manager does.
//!
//! Responsibilities: `SIGTERM` and `SIGINT` end the `run` command with success.
//!
//! Does not own: the session and its goodbye (see `aa-runtime`).
//!
//! Dependencies: the `aa-service` program, `rcgen`, the `kill` command.
//!
//! Constraints: Unix; loopback only and no display; the certificate and key are
//! generated at run time, written to the temporary directory and removed.

use std::fs;
use std::io::{BufRead, BufReader};
use std::net::{Ipv4Addr, TcpListener};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use rcgen::generate_simple_self_signed;

/// Options that keep a program that can show and play off the display and the
/// speakers.
const NO_WINDOW: &[&str] = if cfg!(feature = "gstreamer") {
    &["--gs-audio-out", "fakesink", "--gs-audio-in", "fakesrc"]
} else {
    &[]
};
/// Longest wait for the program to end.
const TIMEOUT: Duration = Duration::from_secs(10);
/// Time between two looks at whether it has ended.
const POLL: Duration = Duration::from_millis(20);

/// Returns the exit of `program`, killing it after [`TIMEOUT`].
fn ended(program: &mut Child) -> Option<std::process::ExitStatus> {
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        if let Some(status) = program.try_wait().expect("wait") {
            return Some(status);
        }
        thread::sleep(POLL);
    }
    let _ = program.kill();
    None
}

/// A signal to stop ends the program like a line of input does.
///
/// Test case: TC-409
/// Verifies: F-19, F-07
#[test]
fn a_signal_stops_the_program() {
    let dir = std::env::temp_dir().join(format!("aa-service-signal-{}", std::process::id()));
    fs::create_dir_all(&dir).expect("directory");
    let own = generate_simple_self_signed(vec!["head unit".to_owned()]).expect("generate");
    let (cert, key) = (dir.join("cert.pem"), dir.join("key.pem"));
    fs::write(&cert, own.cert.pem()).expect("certificate");
    fs::write(&key, own.signing_key.serialize_pem()).expect("key");
    // Nothing listens on it once the listener is gone.
    let free = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
    let address = free.local_addr().expect("address").to_string();
    drop(free);

    for signal in ["TERM", "INT"] {
        let mut program = Command::new(env!("CARGO_BIN_EXE_aa-service"))
            .args(["run", "--cert"])
            .arg(&cert)
            .arg("--key")
            .arg(&key)
            .args(["--tcp-connect", &address])
            .args(NO_WINDOW)
            // Keeps the window off the display.
            .env("SDL_VIDEODRIVER", "dummy")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start");
        let mut lines = BufReader::new(program.stdout.take().expect("output")).lines();
        // It says this once it is ready to be stopped.
        lines.next().expect("a line").expect("line");
        let sent = Command::new("kill")
            .args(["-s", signal, &program.id().to_string()])
            .status()
            .expect("kill");
        assert!(sent.success());
        // Read on, or a full pipe could hold the program up.
        let reader = thread::spawn(move || lines.map_while(Result::ok).count());
        let status = ended(&mut program);
        reader.join().expect("reader");
        assert!(
            status.is_some_and(|status| status.success()),
            "SIG{signal}: {status:?}"
        );
    }
    let _ = fs::remove_dir_all(&dir);
}
