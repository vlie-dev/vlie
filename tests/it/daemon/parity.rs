// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a call through the daemon answers, writes and changes, against the
//! same command without it (`REQ-0768`).

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};

use super::{Home, project};

/// The model of the fake Gradle build in [`write_build`].
const MODEL: &str = r#"{"version": 2, "build_system": "gradle", "modules": [{"id": ":app",
"path": ".", "source_roots": [{"path": "src", "kind": "source", "language": "java",
"generated": false}]}]}"#;

/// Makes `root` a Gradle build whose wrapper runs `script`, or `batch` on
/// Windows, when Vlie asks it for the model.
pub(super) fn write_build(root: &Path, script: &str, batch: &str) {
    std::fs::write(root.join("settings.gradle"), "").unwrap();
    std::fs::write(root.join("model.json"), MODEL).unwrap();
    let wrapper = root.join("gradlew");
    let script =
        format!("#!/bin/sh\ncase \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n{script}\n");
    std::fs::write(&wrapper, script).unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(
        &wrapper,
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    let batch = format!(
        "@echo off\r\necho %* | findstr vlieProjectModel >nul || exit /b 0\r\n{}\r\n",
        batch.replace('\n', "\r\n")
    );
    std::fs::write(root.join("gradlew.bat"), batch).unwrap();
}

/// What a build does in one of the runs that are compared.
#[derive(Copy, Clone, Debug)]
enum Build {
    None,
    Succeeds,
    Fails,
}

impl Build {
    fn write(self, root: &Path) {
        match self {
            Build::None => {}
            Build::Succeeds => write_build(
                root,
                "mkdir -p .vlie && cp model.json .vlie/sync-output.json",
                "if not exist .vlie mkdir .vlie\ncopy model.json .vlie\\sync-output.json >nul",
            ),
            Build::Fails => write_build(
                root,
                "echo 'BUILD FAILED: broken script' >&2\nexit 1",
                "echo BUILD FAILED: broken script 1>&2\nexit /b 1",
            ),
        }
    }
}

/// What one command answered.
#[derive(Debug, PartialEq)]
struct Answer {
    status: ExitStatus,
    stdout: String,
    stderr: String,
}

/// Files by their path, each with its mode and text.
type Files = BTreeMap<String, (u32, String)>;

/// Every file below `root`.
fn files(root: &Path) -> Files {
    let mut found = BTreeMap::new();
    let mut directories = vec![root.to_owned()];
    while let Some(directory) = directories.pop() {
        let Ok(entries) = std::fs::read_dir(directory) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                directories.push(path);
                continue;
            }
            let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
            let name = path.strip_prefix(root).unwrap().display().to_string();
            // The ID of a sync's run is its process and time.
            let text: Vec<&str> = text
                .lines()
                .filter(|line| !line.trim_start().starts_with("\"run\":"))
                .collect();
            found.insert(name, (mode(&path), without_times(&text.join("\n"))));
        }
    }
    found
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    std::os::unix::fs::PermissionsExt::mode(&path.metadata().unwrap().permissions())
}

#[cfg(windows)]
fn mode(_path: &Path) -> u32 {
    0
}

/// `text` with the digits of each time such as `2026-12-19T08:15:00Z`, which
/// two runs never share, replaced by zeros.
fn without_times(text: &str) -> String {
    const SHAPE: &[u8] = b"0000-00-00T00:00:00";

    let mut bytes = text.as_bytes().to_vec();
    for start in 0..bytes.len().saturating_sub(SHAPE.len() - 1) {
        let time = &mut bytes[start..start + SHAPE.len()];
        let is_time = time.iter().zip(SHAPE).all(|(byte, shape)| match shape {
            b'0' => byte.is_ascii_digit(),
            other => byte == other,
        });
        if is_time {
            time.copy_from_slice(SHAPE);
        }
    }
    String::from_utf8(bytes).unwrap()
}

/// The answers of `steps`, run one after another in a new project with
/// `build`, and every file of the project and of the user's configuration
/// afterwards.
fn run(
    home: &Home,
    build: Build,
    steps: &[&[&str]],
    vlie: &dyn Fn() -> Command,
) -> (Vec<Answer>, [Files; 2]) {
    // The same paths in both runs, because reports and trust name them.
    let root = home.dir.path().join("project");
    let config = home.dir.path().join("config");
    std::fs::create_dir_all(root.join("src")).unwrap();
    for (name, text) in [
        ("A.java", "class   A {}\n"),
        ("B.java", "class B {"),
        ("K.kt", "class   K\n"),
        ("L.kt", "fun broken(): Int = missing()\n"),
    ] {
        std::fs::write(root.join("src").join(name), text).unwrap();
    }
    std::fs::write(root.join("config.toml"), "[lint]\nenabled = false\n").unwrap();
    build.write(&root);
    let answers = steps
        .iter()
        .map(|args| {
            let mut child = vlie()
                .args(*args)
                .current_dir(&root)
                .env("VLIE_STORE", "0")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let input = child.stdin.take().unwrap();
            // A command that reads no input may end before it is written.
            drop((&input).write_all(b"class   C {}\n"));
            drop(input);
            let output = child.wait_with_output().unwrap();
            Answer {
                status: output.status,
                stdout: without_times(&String::from_utf8(output.stdout).unwrap()),
                stderr: String::from_utf8(output.stderr).unwrap(),
            }
        })
        .collect();
    let left = [files(&root), files(&config)];
    std::fs::remove_dir_all(&root).unwrap();
    drop(std::fs::remove_dir_all(&config));
    (answers, left)
}

/// REQ-9954: a script reports an invalid stack size once on stderr in
/// both execution modes, including when it loads a semantic workspace.
#[test]
fn eval_reports_the_stack_size_warning_through_the_daemon() {
    let home = Home::new();
    let root = project();
    let run = |standalone: bool| {
        let mut command = home.vlie();
        command.env("VLIE_STACK_SIZE", "8");
        if standalone {
            command.arg("--no-daemon");
        }
        command
            .args([
                "eval",
                "--quiet",
                "workspace.files().total",
                "--no-sync",
                "--root",
            ])
            .arg(root.path())
            .output()
            .unwrap()
    };
    let forwarded = run(false);
    let alone = run(true);
    assert!(forwarded.status.success(), "{forwarded:?}");
    assert_eq!(forwarded.status, alone.status);
    assert_eq!(forwarded.stdout, alone.stdout);
    assert_eq!(forwarded.stderr, alone.stderr);
    assert_eq!(
        String::from_utf8_lossy(&forwarded.stderr)
            .matches("VLIE_STACK_SIZE")
            .count(),
        1
    );
    assert_eq!(home.answered(), 1);
    home.only_daemon();
}

/// REQ-0768: a call sees the arguments, directory, environment and terminal of
/// its own client, and answers, writes and changes what a run without the
/// daemon does.
#[test]
fn a_call_does_what_a_run_without_the_daemon_does() {
    let home = Home::new();
    // The daemon starts with none of what the calls below bring along, and
    // with a variable of its own, which has `check` report its phases.
    let first = home
        .vlie()
        .args(["check", "--all", "--quiet", "--project"])
        .arg(project().path())
        .env("VLIE_PHASES", "1")
        .output()
        .unwrap();
    assert!(!first.stderr.is_empty(), "{first:?}");
    let mut expected = 1;

    let fails = Some(2);
    // Each run's build, and its commands with the exit codes they must have.
    type Step = (&'static [&'static str], Option<i32>);
    let runs: &[(Build, &[Step])] = &[
        (Build::None, &[(&["check", "--quiet"], Some(1))]),
        (
            Build::None,
            &[(&["check", "--quiet", "--format", "json", "src/.."], Some(1))],
        ),
        (
            Build::None,
            &[(&["check", "--quiet", "--color", "always"], Some(1))],
        ),
        (
            Build::None,
            &[(&["check", "--quiet", "--output", "report.txt"], Some(1))],
        ),
        (
            Build::None,
            &[(&["check", "--quiet", "--fail-on", "bogus"], fails)],
        ),
        (Build::None, &[(&["check", "--project", "missing"], fails)]),
        (
            Build::None,
            &[(&["check", "--dump-cst", "--file", "src/K.kt"], Some(0))],
        ),
        (
            Build::None,
            &[
                (&["fmt", "--check", "src/A.java", "src/K.kt"], Some(1)),
                (&["fmt", "--diff", "src/A.java", "src/K.kt"], Some(0)),
                (&["fmt", "src/A.java", "src/K.kt"], Some(0)),
                (&["fmt", "--check", "src/A.java", "src/K.kt"], Some(0)),
            ],
        ),
        (
            Build::None,
            &[
                (&["fmt", "--stdin", "--language", "java"], Some(0)),
                (&["fmt", "--stdin", "--language", "kotlin"], Some(0)),
            ],
        ),
        (
            Build::None,
            &[
                (&["eval", "--quiet", "workspace.files().total"], Some(0)),
                (&["run", "--quiet", "no-such-script"], fails),
            ],
        ),
        (
            Build::None,
            &[(&["sync"], fails), (&["trust", "--revoke"], Some(0))],
        ),
        (
            Build::None,
            &[(&["sync", "--build-system", "maven"], fails)],
        ),
        (
            Build::Succeeds,
            &[
                (&["sync"], fails),
                (&["sync", "--trust", "--capture", "off"], Some(0)),
                (&["trust"], Some(0)),
                (&["check", "--quiet"], Some(1)),
                (&["trust", "--revoke"], Some(0)),
                (&["trust"], Some(0)),
                (&["sync"], fails),
            ],
        ),
        (
            Build::Fails,
            &[(&["sync", "--trust"], fails), (&["trust"], Some(0))],
        ),
    ];
    for (build, steps) in runs {
        let commands: Vec<&[&str]> = steps.iter().map(|(args, _)| *args).collect();
        let forwarded = run(&home, *build, &commands, &|| home.vlie());
        let alone = run(&home, *build, &commands, &|| {
            let mut vlie = home.vlie();
            vlie.arg("--no-daemon");
            vlie
        });
        assert_eq!(forwarded, alone, "{build:?} {commands:?}");
        for (answer, (args, code)) in alone.0.iter().zip(*steps) {
            assert_eq!(answer.status.code(), *code, "{args:?}: {answer:?}");
        }
        if matches!(build, Build::Succeeds) {
            let [project, config] = &forwarded.1;
            let model = Path::new(".vlie").join("project.json");
            assert!(project.contains_key(&model.display().to_string()));
            let list = Path::new("vlie").join("trust.toml");
            assert!(config.contains_key(&list.display().to_string()));
        }
        // The client refuses a command line it can't read by itself.
        expected += commands.iter().filter(|c| !c.contains(&"bogus")).count();
        assert_eq!(home.answered(), expected, "{commands:?}: {}", home.log());
    }
    home.only_daemon();
}

/// A script's own input, as in `while read f; do vlie check "$f"; done`,
/// stays the script's.
#[cfg(unix)]
#[test]
fn a_command_leaves_input_it_does_not_read() {
    let (home, project) = (Home::new(), project());
    let script = "echo kept | { \"$0\" check --quiet >/dev/null; cat; }";
    let output = home
        .configured("sh")
        .args(["-c", script, &crate::vlie_bin()])
        .current_dir(project.path())
        .output()
        .unwrap();
    assert_eq!(output.stdout, b"kept\n", "{output:?}");
    assert_eq!(home.answered(), 1, "{}", home.log());
}

/// REQ-0768: the client's umask decides the mode of what a command writes.
#[cfg(unix)]
#[test]
fn a_call_writes_files_under_its_clients_umask() {
    use std::os::unix::fs::PermissionsExt as _;

    let (home, project) = (Home::new(), project());
    let script = "umask \"$1\"; exec \"$0\" check --quiet --output \"$2\"";
    // The first call starts the daemon under 077. The call under 022
    // therefore exercises the worker handoff with a different umask.
    for (mask, path, mode) in [
        ("077", "private.txt", 0o600),
        ("022", "report.txt", 0o644),
        // Replacing an existing report keeps its access permissions, even
        // when the next call has a different umask.
        ("077", "report.txt", 0o644),
        ("022", "private.txt", 0o600),
    ] {
        let status = home
            .configured("sh")
            .args(["-c", script, &crate::vlie_bin(), mask, path])
            .current_dir(project.path())
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(1), "umask {mask}: {path}");
        let report = project.path().join(path).metadata().unwrap();
        assert_eq!(
            report.permissions().mode() & 0o777,
            mode,
            "umask {mask}: {path}"
        );
    }
    assert_eq!(home.answered(), 4, "{}", home.log());
}

/// REQ-0722: the matching launch path answers in the daemon's process,
/// with each call's relative paths and output options.
#[test]
fn retained_checks_match_standalone_options() {
    let home = Home::new();
    let first = home
        .vlie()
        .env("VLIE_STORE", "0")
        .args(["check", "--all", "--quiet", "--project"])
        .arg(project().path())
        .output()
        .unwrap();
    assert_eq!(first.status.code(), Some(1));
    let runs: &[&[&str]] = &[
        &["check", "--quiet"],
        &["check", "--quiet", "--format", "json", "src/.."],
        &["check", "--quiet", "--color", "always"],
        &["check", "--quiet", "--output", "report.txt"],
        &[
            "check",
            "--quiet",
            "--config",
            "config.toml",
            "--file",
            "src/B.java",
        ],
    ];
    let forwarded = run(&home, Build::None, runs, &|| home.vlie());
    let standalone = run(&home, Build::None, runs, &|| {
        let mut command = home.vlie();
        command.arg("--no-daemon");
        command
    });
    assert_eq!(forwarded, standalone);
    assert!(
        forwarded
            .0
            .iter()
            .all(|answer| answer.status.code() == Some(1))
    );
    assert_eq!(
        home.log()
            .matches("this process runs a command call")
            .count(),
        1 + runs.len(),
        "{}",
        home.log()
    );
    home.only_daemon();
}
