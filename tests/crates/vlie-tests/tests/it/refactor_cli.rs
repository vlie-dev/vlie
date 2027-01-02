// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Platform and Git integration for `vlie refactor` (`SPC-0750`, `REQ-6221`).
//! The stable command scenarios live under `tests/commands/refactor/`.

use std::path::Path;
use std::process::Command;

use crate::script_cli::{run, stderr, write};
use crate::vlie_command;

fn range_arg(path: &Path, text: &str, needle: &str) -> String {
    let start_byte = text.find(needle).expect("needle present in fixture");
    let end_byte = start_byte + needle.len();
    let (sl, sc) = line_col(text, start_byte);
    let (el, ec) = line_col(text, end_byte);
    format!("{}:{sl}:{sc}-{el}:{ec}", path.display())
}

fn line_col(text: &str, byte_offset: usize) -> (usize, usize) {
    let prefix = &text[..byte_offset];
    let line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
    let col = prefix.rsplit('\n').next().unwrap_or("").chars().count() + 1;
    (line, col)
}

#[test]
fn apply_refuses_uncommitted_changes_unless_allow_dirty() {
    let root = tempfile::tempdir().expect("tempdir");
    let root = root.path();
    let config = tempfile::tempdir().expect("tempdir");
    let java = "class Calc {\n    int compute() {\n        return 12 + 30;\n    }\n}\n";
    let kotlin = "fun compute(): Int {\n    return 12 + 30\n}\n";
    write(root, "src/Calc.java", java);
    write(root, "src/Calc.kt", kotlin);
    let run = |args: &[&str]| run(config.path(), root, args);
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .expect("git runs");
        assert!(output.status.success(), "{}", stderr(&output));
    };
    let apply = |target: &str, extra: &[&str]| {
        let mut args = vec!["refactor", "extract-local-variable", target];
        args.extend(["--apply", "--no-sync"]);
        args.extend(extra);
        run(&args)
    };
    let refused = |target: &str, path: &str, text: &str, reason: &str| {
        let output = apply(target, &[]);
        assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
        assert!(stderr(&output).contains(reason), "{}", stderr(&output));
        let kept = std::fs::read_to_string(root.join(path)).expect("kept");
        assert_eq!(kept, text, "{path} was written");
    };
    let java_target = range_arg(&root.join("src/Calc.java"), java, "12 + 30");
    let kotlin_target = range_arg(&root.join("src/Calc.kt"), kotlin, "12 + 30");

    refused(
        &java_target,
        "src/Calc.java",
        java,
        "not under version control",
    );
    git(&["init"]);
    git(&["add", "src"]);
    git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.com",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-m",
        "initial",
    ]);
    refused(&java_target, "src/Calc.java", java, "is not trusted");
    let trust = run(&["trust", "--grant"]);
    assert!(trust.status.success(), "{}", stderr(&trust));

    for (target, path, source) in [
        (&java_target, "src/Calc.java", java),
        (&kotlin_target, "src/Calc.kt", kotlin),
    ] {
        let changed = format!("{source}// local edit\n");
        write(root, path, &changed);
        refused(target, path, &changed, "refusing to write dirty file(s)");
        let applied = apply(target, &["--allow-dirty"]);
        assert!(applied.status.success(), "{}", stderr(&applied));
        let updated = std::fs::read_to_string(root.join(path)).expect("written");
        assert_ne!(updated, changed);
        assert!(updated.ends_with("// local edit\n"), "{updated}");
    }

    // A committed file is written without the flag.
    write(root, "src/Calc.java", java);
    let applied = apply(&java_target, &[]);
    assert!(applied.status.success(), "{}", stderr(&applied));
    let updated = std::fs::read_to_string(root.join("src/Calc.java")).expect("written");
    assert!(updated.contains("int value = 12 + 30;"), "{updated}");
}

#[test]
fn apply_preserves_utf8_bom_and_iso_8859_1_encoding() {
    // UTF-8 with BOM
    let bom_dir = tempfile::tempdir().expect("tempdir");
    let bom_file = bom_dir.path().join("Calc.java");
    let source = "class Calc {\n    int compute() {\n        return 12 + 30;\n    }\n}\n";
    let mut bom_bytes = vec![0xEF, 0xBB, 0xBF];
    bom_bytes.extend_from_slice(source.as_bytes());
    std::fs::write(&bom_file, &bom_bytes).expect("write BOM fixture");
    let bom_target = range_arg(&bom_file, source, "12 + 30");

    let apply_bom = vlie_command()
        .current_dir(bom_dir.path())
        .args([
            "refactor",
            "extract-local-variable",
            &bom_target,
            "--apply",
            "--allow-dirty",
        ])
        .output()
        .expect("run vlie refactor --apply on BOM file");
    assert_eq!(
        apply_bom.status.code(),
        Some(0),
        "stderr={}",
        String::from_utf8_lossy(&apply_bom.stderr)
    );
    let updated_bom = std::fs::read(&bom_file).expect("read BOM file");
    assert!(updated_bom.starts_with(&[0xEF, 0xBB, 0xBF]), "BOM was lost");
    let bom_text = std::str::from_utf8(&updated_bom[3..]).expect("valid utf-8 after BOM");
    assert!(
        bom_text.contains("final int value = 12 + 30;"),
        "{bom_text}"
    );

    // ISO-8859-1 with non-ASCII byte (0xE9 = 'é')
    let latin_dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir(latin_dir.path().join(".vlie")).expect("mkdir .vlie");
    std::fs::create_dir(latin_dir.path().join("src")).expect("mkdir src");
    std::fs::write(
        latin_dir.path().join(".vlie/project.json"),
        serde_json::json!({"version": 2, "model_features": vlie_sync_dispatch::MODEL_FEATURES, "build_files": {},"modules":[{"id":"app",
            "source_roots":[{"path":"src","kind":"source","language":"java"}],
            "compiler":{"java_compiler_args":["-encoding","ISO-8859-1"]}}]}).to_string(),
    )
    .expect("write project.json");
    let latin_file = latin_dir.path().join("src/Calc.java");
    let latin_source =
        "// caf\u{00E9}\nclass Calc {\n    int compute() {\n        return 12 + 30;\n    }\n}\n";
    let latin_bytes: Vec<u8> = latin_source.chars().map(|c| c as u8).collect();
    std::fs::write(&latin_file, &latin_bytes).expect("write ISO-8859-1 fixture");
    let latin_target = range_arg(&latin_file, latin_source, "12 + 30");

    let apply_latin = vlie_command()
        .current_dir(latin_dir.path())
        .args([
            "refactor",
            "--no-sync",
            "extract-local-variable",
            &latin_target,
            "--apply",
            "--allow-dirty",
        ])
        .output()
        .expect("run vlie refactor --apply on ISO-8859-1 file");
    assert_eq!(
        apply_latin.status.code(),
        Some(0),
        "stderr={}",
        String::from_utf8_lossy(&apply_latin.stderr)
    );
    let updated_latin = std::fs::read(&latin_file).expect("read ISO-8859-1 file");
    assert!(
        updated_latin.windows(5).any(|w| w == b"caf\xe9\n"),
        "ISO-8859-1 byte 0xE9 was not preserved: {updated_latin:?}"
    );
    assert!(
        updated_latin
            .windows(26)
            .any(|w| w == b"final int value = 12 + 30;"),
        "expected edit missing in ISO-8859-1 output"
    );
}

#[cfg(unix)]
#[test]
fn apply_refuses_symlink_operand_without_modifying_target() {
    let dir = tempfile::tempdir().expect("tempdir");
    let target_file = dir.path().join("Real.java");
    let link_file = dir.path().join("Link.java");
    let source = "class Real {\n    int compute() {\n        return 12 + 30;\n    }\n}\n";
    std::fs::write(&target_file, source).expect("write real file");
    std::os::unix::fs::symlink(&target_file, &link_file).expect("create symlink");
    let range = range_arg(&link_file, source, "12 + 30");

    let output = vlie_command()
        .current_dir(dir.path())
        .args([
            "refactor",
            "extract-local-variable",
            &range,
            "--apply",
            "--allow-dirty",
        ])
        .output()
        .expect("run vlie refactor --apply on symlink");
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        std::fs::read_to_string(&target_file).expect("read real file"),
        source,
        "symlink target must not be modified"
    );
}
