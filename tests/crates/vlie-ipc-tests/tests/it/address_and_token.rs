// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::ErrorKind;
use std::path::Path;

use vlie_ipc::wire::Expected;
use vlie_ipc::{Address, Error, Listener, Token};

use super::wire_fixture::{MAX_HELLO, Random, admission, hello, range};

/// Whether a listener that asks for `token` admits a client that sends `offered`.
async fn matches_token(token: &Token, offered: &str) -> bool {
    let expected = Expected {
        build_id: None,
        token: Some(token),
        versions: range(1, 1),
    };
    let (outcome, answer) = admission(&hello("build", range(1, 1), offered), &expected).await;
    match outcome {
        Ok(()) => true,
        Err(Error::Unauthenticated) => {
            assert_eq!(answer, b"");
            false
        }
        Err(error) => panic!("unexpected token admission error: {error}"),
    }
}

/// The kind of the error that refuses a token file, whose text names the file.
fn refused(file: &Path) -> (ErrorKind, String) {
    let error = Token::from_file(file).unwrap_err();
    let text = error.to_string();
    assert!(text.contains(&file.display().to_string()), "{text}");
    (error.kind(), text)
}

#[test]
fn the_address_forms_parse_and_print() {
    let tcp = |host: &str, port| Address::Tcp {
        host: host.to_owned(),
        port,
    };
    for (text, address) in [
        (
            "unix:///run/vlie/vlied.sock",
            Address::Unix("/run/vlie/vlied.sock".into()),
        ),
        (
            r"npipe://\\.\pipe\vlied",
            Address::Pipe(r"\\.\pipe\vlied".to_owned()),
        ),
        (
            "tcp://host.docker.internal:7450",
            tcp("host.docker.internal", 7450),
        ),
        ("tcp://127.0.0.1:0", tcp("127.0.0.1", 0)),
        ("tcp://host:65535", tcp("host", 65535)),
        ("tcp://[::1]:7450", tcp("::1", 7450)),
    ] {
        assert_eq!(text.parse(), Ok(address.clone()), "{text}");
        assert_eq!(address.to_string(), text);
    }
    for text in [
        "",
        "elsewhere:1",
        "unix://",
        "unix://relative/vlied.sock",
        "UNIX:///run/vlied.sock",
        r"npipe://\\.\pipe\",
        "npipe://vlied",
        "npipe://",
        "tcp://host",
        "tcp://host:",
        "tcp://:1",
        "tcp://host:65536",
        "tcp://host:+80",
        "tcp://host:-1",
        "tcp://host: 80",
        "tcp://::1:80",
        "tcp://[::1:80",
        "tcp://[::1]80",
        "tcp://host/x:1",
    ] {
        let error = text.parse::<Address>().unwrap_err().to_string();
        assert!(error.contains(&format!("\"{text}\"")), "{error}");
    }
}

#[test]
fn address_syntax_rejects_malformed_hosts_and_nul_paths() {
    for text in [
        "tcp://[host]:80",
        "tcp://[127.0.0.1]:80",
        "tcp://[not::ipv6]:80",
        "tcp://[fe80::1%]:80",
        "tcp://[fe80::1%a%b]:80",
        "tcp://[fe80::1%a:b]:80",
        "tcp://[%eth0:1]:80",
        "tcp://host]:80",
        "tcp://[::1]]:80",
        "tcp://host name:80",
        "tcp://host\0name:80",
        "tcp://host\u{a0}name:80",
        r"tcp://host\name:80",
        "tcp://user@host:80",
        "tcp://host?query:80",
        "tcp://host#part:80",
        "unix:///path\0suffix",
        "unix:///path/",
        "unix:///path/.",
        "unix:///path/..",
        "unix:///",
        "npipe://\\\\.\\pipe\\name\0suffix",
        r"npipe://\\another-host\pipe\name",
        r"npipe://\\.\pipe\name\child",
        r"npipe://\\.\pipe\name/child",
    ] {
        assert!(text.parse::<Address>().is_err(), "{text:?}");
    }
    for text in [
        "tcp://[2001:db8::1]:80",
        "tcp://[fe80::1%3]:80",
        "tcp://[fe80::1%eth0]:80",
        "tcp://host-name:80",
        "unix:///path with space",
        "unix:///dir./..name",
        r"npipe://\\.\PIPE\name",
    ] {
        assert_eq!(text.parse::<Address>().unwrap().to_string(), text);
    }
}

/// An engine hands its address to another one as text, which must lead to the same place.
#[test]
fn any_text_is_refused_or_is_an_address_that_prints_as_itself() {
    let starts = ["tcp://", "tcp://[::1", "unix:///", r"npipe://\\.\pipe\", ""];
    let pieces = [
        "tcp://", "/", r"\", ":", "::1", "[", "]:", "%", "host", "é", "0", "80", "65536", "+", ".",
        "..", " ", "vlied-",
    ];
    let mut parsed = 0;
    for seed in 0..20_000 {
        let mut random = Random(seed);
        let mut text = random.pick(&starts).to_owned();
        text.extend((0..random.below(6)).map(|_| random.pick(&pieces)));
        if let Ok(address) = text.parse::<Address>() {
            parsed += 1;
            assert_eq!(address.to_string().parse(), Ok(address), "{text:?}");
        }
    }
    assert!((1000..19_000).contains(&parsed), "{parsed}");
}

/// Whether `address` belongs to the local endpoint of some build. The directory doesn't exist, so
/// a name that is free to use still binds nothing.
async fn is_reserved(address: &str) -> bool {
    let address = address.parse().unwrap();
    match Listener::bind_at(&address, None).await {
        Ok(_) => false,
        Err(error) => {
            let reserved = error.kind() == ErrorKind::InvalidInput;
            assert_eq!(reserved, error.to_string().contains("reserved"), "{error}");
            reserved
        }
    }
}

#[tokio::test]
async fn only_the_names_of_local_sockets_are_reserved() {
    let digest = "1234567890abcdef1234567890abcdef";
    for (name, reserved) in [
        (format!("vlied-{digest}.sock"), true),
        (format!("vlied-{digest}"), true),
        (format!("vlied-{digest}.lock"), true),
        (format!("vlied-{digest}.sock.vlied.lock"), true),
        (format!("VLIED-{}.SOCK", digest.to_uppercase()), true),
        (format!("vlied-{digest}0.sock"), false),
        (format!("vlied-{}.sock", &digest[1..]), false),
        (format!("vlied-{}g.sock", &digest[1..]), false),
        (format!("vlied-x.{digest}"), false),
        (format!("xvlied-{digest}.sock"), false),
        (format!("{digest}.sock"), false),
        ("vlied-.sock".to_owned(), false),
        ("vlied.sock".to_owned(), false),
        ("v".to_owned(), false),
    ] {
        let address = format!("unix:///nowhere-vlie-ipc-test/{name}");
        assert_eq!(is_reserved(&address).await, reserved, "{name}");
    }
}

#[tokio::test]
async fn only_the_names_of_local_pipes_are_reserved() {
    let digest = "1234567890abcdef1234567890abcdef";
    let place = "0123456789abcdef";
    for (name, reserved) in [
        (format!("vlied-S-1-5-21-100-{digest}"), true),
        (format!("vlied-S-1-5-21-100-{digest}-{place}"), true),
        (format!("VLIED-s-1-{}", digest.to_uppercase()), true),
        // No user, no digest, and a digest of another length.
        (format!("vlied-{digest}"), false),
        (format!("vlied-{digest}-{place}"), false),
        (format!("vlied-S--{digest}"), false),
        (format!("vlied-S-{place}"), false),
        (format!("vlied-T-1-{digest}"), false),
        (format!("vlied-S-1-5-{}", &digest[1..]), false),
        (format!("vlied-S-1-5-{digest}-{}", &place[1..]), false),
        (format!("vlied-S-1-5-{place}-{digest}x"), false),
        ("vlied-custom".to_owned(), false),
        ("vlied-".to_owned(), false),
        (format!("other-S-1-5-{digest}"), false),
    ] {
        let address = format!(r"npipe://\\.\pipe\{name}");
        assert_eq!(is_reserved(&address).await, reserved, "{name}");
    }
}

#[tokio::test]
async fn a_token_is_trimmed_hidden_and_compared_whole() {
    let token = Token::new(" secret\n").unwrap();
    assert!(matches_token(&token, "secret").await);
    for other in ["", "secre", "secrets", "Secret"] {
        assert!(!matches_token(&token, other).await, "{other:?}");
    }
    assert!(matches_token(&Token::new("\tse cret\r\n").unwrap(), "se cret").await);
    assert_eq!(format!("{token:?}"), "Token(..)");
    assert!(Token::new(" \n").is_none());
    assert!(Token::new("").is_none());
}

#[tokio::test]
async fn a_token_file_holds_one_token() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("token");
    std::fs::write(&file, "secret\n").unwrap();
    assert!(matches_token(&Token::from_file(&file).unwrap(), "secret").await);

    for empty in ["", "\n"] {
        std::fs::write(&file, empty).unwrap();
        let (kind, text) = refused(&file);
        assert_eq!(kind, ErrorKind::InvalidData, "{empty:?}");
        assert!(text.contains("empty"), "{text}");
    }
    std::fs::write(&file, [b'a', 0xFF]).unwrap();
    assert_eq!(refused(&file).0, ErrorKind::InvalidData);
    assert_eq!(
        refused(&directory.path().join("absent")).0,
        ErrorKind::NotFound
    );
}

#[tokio::test]
async fn token_file_contents_have_a_bounded_size() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("token");
    let secret = "x".repeat(3 * 1024);
    for padding in [1, 1024] {
        std::fs::write(&file, format!("{secret}{}", "\n".repeat(padding))).unwrap();
        assert!(matches_token(&Token::from_file(&file).unwrap(), &secret).await);
    }

    std::fs::write(&file, format!("{secret}x")).unwrap();
    let (kind, text) = refused(&file);
    assert_eq!(kind, ErrorKind::InvalidData);
    assert!(text.contains("exceeds 3 KiB"), "{text}");

    std::fs::write(&file, format!("{secret}{}", " ".repeat(1025))).unwrap();
    let (kind, text) = refused(&file);
    assert_eq!(kind, ErrorKind::InvalidData);
    assert!(text.contains("exceeds 4 KiB"), "{text}");

    // A complete UTF-8 payload crosses the byte cap in the middle of
    // a four-byte scalar. Its size, rather than decoding, is the error.
    std::fs::write(&file, format!("{}😀", "x".repeat(MAX_HELLO))).unwrap();
    let (kind, text) = refused(&file);
    assert_eq!(kind, ErrorKind::InvalidData);
    assert!(text.contains("exceeds 4 KiB"), "{text}");
}

#[test]
fn only_a_regular_file_holds_a_token() {
    let directory = tempfile::tempdir().unwrap();
    assert!(Token::from_file(directory.path()).is_err());
    #[cfg(unix)]
    {
        assert_eq!(refused(directory.path()).0, ErrorKind::InvalidData);
        // Opening a FIFO without a writer would block a start for good.
        let fifo = directory.path().join("fifo");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        assert_eq!(refused(&fifo).0, ErrorKind::InvalidData);
    }
}

/// The memory of this process is a regular file whose first page can't be read.
#[cfg(target_os = "linux")]
#[test]
fn a_token_file_that_cannot_be_read_is_named() {
    let (kind, text) = refused(Path::new("/proc/self/mem"));
    assert_ne!(kind, ErrorKind::InvalidData, "{text}");
}
