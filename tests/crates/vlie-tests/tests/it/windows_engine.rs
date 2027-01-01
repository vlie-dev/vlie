// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Windows link between `vlie` and its engine: interrupts that arrive
//! while the engine starts, Ctrl+C on a console, and a killed client
//! (`REQ-8265`).

use std::io::{BufRead as _, BufReader, Read as _};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcessId, OpenProcess, PROCESS_SYNCHRONIZE,
};

use crate::daemon::process::{interrupt, interruptible};

/// `STATUS_CONTROL_C_EXIT`.
const INTERRUPTED_EXIT: i32 = 0xC000_013A_u32.cast_signed();

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("A.java"), "class A {}\n").unwrap();
    dir
}

fn exit_code_within(child: &mut Child, bound: Duration) -> Option<i32> {
    let deadline = Instant::now() + bound;
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status.code();
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the process still runs after {bound:?}");
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// The engine as a client starts it, with an interrupt already recorded: the
/// console's own event reached nothing, as during the engine's start.
fn run_engine_after_an_interrupt(command: &[&str]) -> Option<i32> {
    let dir = project();
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: std::ptr::null_mut(),
        bInheritHandle: 1,
    };
    // SAFETY: `attributes` is valid for the call; the event is unnamed,
    // manual-reset and already set.
    let event: HANDLE = unsafe { CreateEventW(&attributes, 1, 1, std::ptr::null()) };
    assert!(!event.is_null());
    // SAFETY: `OpenProcess` takes no pointer; the handle names this process.
    let client = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 1, GetCurrentProcessId()) };
    assert!(!client.is_null());

    let mut child = Command::new(crate::vlied_beside(&crate::vlie_bin()))
        .arg("--oneshot")
        .arg(format!("--client-process={}", client.addr()))
        .arg(format!("--interrupt-event={}", event.addr()))
        .args(command)
        .current_dir(dir.path())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let code = exit_code_within(&mut child, Duration::from_secs(60));
    // SAFETY: both handles were opened above and are closed once.
    unsafe {
        CloseHandle(event);
        CloseHandle(client);
    }
    code
}

#[test]
fn an_interrupt_during_the_engines_start_ends_a_watch_cleanly() {
    assert_eq!(
        run_engine_after_an_interrupt(&["check", "--watch"]),
        Some(0)
    );
}

#[test]
fn an_interrupt_during_the_engines_start_ends_any_other_command() {
    // The language server waits on its input, so it can't finish first.
    assert_eq!(
        run_engine_after_an_interrupt(&["lsp"]),
        Some(INTERRUPTED_EXIT)
    );
}

#[test]
fn ctrl_c_on_its_console_ends_a_watch_cleanly() {
    let dir = project();
    let mut child = interruptible(&mut crate::vlie_command())
        .args(["check", "--watch", "--project"])
        .arg(dir.path())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stderr = child.stderr.take().unwrap();
    let (ready, started) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if line.contains("Watching for changes") {
                let _ = ready.send(());
            }
        }
    });
    started
        .recv_timeout(Duration::from_secs(60))
        .expect("the watch becomes ready");

    interrupt(child.id());
    let code = exit_code_within(&mut child, Duration::from_secs(30));

    assert_eq!(code, Some(0));
}

#[test]
fn killing_the_client_ends_its_engine() {
    let mut child = crate::vlie_command()
        .arg("lsp")
        // Held open, so only the client's death can end the server.
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let _stdin = child.stdin.take();
    let mut stdout = child.stdout.take().unwrap();
    let (closed, ended) = mpsc::channel();
    // Its end comes once neither the client nor the engine holds it.
    std::thread::spawn(move || {
        let mut rest = Vec::new();
        let _ = stdout.read_to_end(&mut rest);
        let _ = closed.send(());
    });
    std::thread::sleep(Duration::from_secs(2));

    child.kill().unwrap();
    child.wait().unwrap();

    ended
        .recv_timeout(Duration::from_secs(30))
        .expect("the engine outlived its client");
}

/// A terminal stderr must not make the worker inherit a piped stdout.
#[test]
fn release_notice_does_not_inherit_stdout() {
    use std::os::windows::process::CommandExt as _;
    use windows_sys::Win32::System::Threading::CREATE_NEW_CONSOLE;

    const CHILD: &str = "VLIE_RELEASE_NOTICE_CONSOLE_TEST";
    if std::env::var_os(CHILD).is_none() {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "windows_engine::release_notice_does_not_inherit_stdout",
            ])
            .env(CHILD, "1")
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn()
            .unwrap();
        assert_eq!(
            exit_code_within(&mut child, Duration::from_secs(60)),
            Some(0)
        );
        return;
    }

    let dir = project();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let proxy = format!("http://{}", listener.local_addr().unwrap());
    let console = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("CONOUT$")
        .unwrap();
    let output = crate::vlie_command()
        .current_dir(dir.path())
        .env("XDG_CONFIG_HOME", dir.path().join("config"))
        .env("ALL_PROXY", &proxy)
        .env("HTTPS_PROXY", &proxy)
        .env("HTTP_PROXY", &proxy)
        .env("all_proxy", &proxy)
        .env("https_proxy", &proxy)
        .env("http_proxy", &proxy)
        .env("NO_PROXY", "")
        .env("no_proxy", "")
        .env_remove("CI")
        .env_remove("VLIE_NO_RELEASE_CHECK")
        .env_remove("VLIE_BUNDLED_SERVER")
        .args(["check", "--no-sync", "--file", "A.java"])
        .stdout(Stdio::piped())
        .stderr(Stdio::from(console))
        .output()
        .unwrap();
    assert!(output.status.success());
    let mut connection = None;
    crate::daemon::eventually("release check reaches the local proxy", || {
        connection = listener.accept().ok().map(|(stream, _)| stream);
        connection.is_some()
    });
    let mut socket = connection.unwrap();
    socket.set_nonblocking(true).unwrap();
    let mut bytes = [0; 4096];
    loop {
        match socket.read(&mut bytes) {
            Ok(0) => panic!("release request ended before stdout closed"),
            Ok(_) => {}
            Err(error) => {
                assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock);
                break;
            }
        }
    }
}
