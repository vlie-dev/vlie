// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! End-to-end CLI smoke tests for `vlie refactor` (`SPC-0750`, `REQ-6221`).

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
fn extract_local_variable_previews_and_applies_on_java_and_kotlin() {
    let java_src = "class Calc {\n    int compute() {\n        return 12 + 30;\n    }\n}\n";
    let kotlin_src = "fun compute(): Int {\n    return 12 + 30\n}\n";

    for (file_name, source, expected_decl, expected_return) in [
        (
            "Calc.java",
            java_src,
            "final int value = 12 + 30;",
            "return value;",
        ),
        ("Calc.kt", kotlin_src, "val int = 12 + 30", "return int"),
    ] {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join(file_name);
        std::fs::write(&file, source).expect("write fixture");
        let target = range_arg(&file, source, "12 + 30");

        // Preview by kind writes nothing and prints a unified diff.
        let preview = vlie_command()
            .current_dir(dir.path())
            .args(["refactor", "refactor.extract", &target])
            .output()
            .expect("run vlie refactor preview");
        assert_eq!(
            preview.status.code(),
            Some(0),
            "preview failed for {file_name}: stderr={}",
            String::from_utf8_lossy(&preview.stderr)
        );
        let diff = String::from_utf8_lossy(&preview.stdout);
        assert!(diff.contains("--- "), "missing diff header: {diff}");
        assert!(diff.contains("+++ "), "missing diff header: {diff}");
        assert!(
            diff.contains(expected_decl),
            "missing extracted declaration in diff for {file_name}: {diff}"
        );
        assert_eq!(
            std::fs::read_to_string(&file).expect("read fixture after preview"),
            source,
            "preview must not modify {file_name}"
        );

        // Apply by provider id writes the edit to disk.
        let apply = vlie_command()
            .current_dir(dir.path())
            .args([
                "refactor",
                "extract-local-variable",
                &target,
                "--apply",
                "--allow-dirty",
            ])
            .output()
            .expect("run vlie refactor --apply");
        assert_eq!(
            apply.status.code(),
            Some(0),
            "apply failed for {file_name}: stderr={}",
            String::from_utf8_lossy(&apply.stderr)
        );
        let updated = std::fs::read_to_string(&file).expect("read fixture after apply");
        assert!(
            updated.contains(expected_decl) && updated.contains(expected_return),
            "unexpected applied content for {file_name}:\n{updated}"
        );
    }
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
fn refactor_passes_provider_options_and_rejects_invalid_ones() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("Calc.java");
    let source = "class Calc {\n    int compute() {\n        return 12 + 30;\n    }\n}\n";
    std::fs::write(&file, source).expect("write fixture");
    let target = range_arg(&file, source, "12 + 30");

    let output = vlie_command()
        .current_dir(dir.path())
        .args([
            "refactor",
            "extract-local-variable",
            &target,
            "--apply",
            "--allow-dirty",
            "--option",
            "name=total",
            "--option",
            "declare_final=false",
        ])
        .output()
        .expect("run vlie refactor with options");
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    let updated = std::fs::read_to_string(&file).expect("read updated file");
    assert!(updated.contains("int total = 12 + 30;"), "{updated}");
    assert!(!updated.contains("final int total"), "{updated}");
    assert!(updated.contains("return total;"), "{updated}");

    // Unknown option exits 2 without modifying disk.
    let bad = vlie_command()
        .current_dir(dir.path())
        .args([
            "refactor",
            "extract-local-variable",
            &range_arg(&file, &updated, "12 + 30"),
            "--option",
            "unknown_key=1",
        ])
        .output()
        .expect("run vlie refactor with unknown option");
    assert_eq!(bad.status.code(), Some(2));
    assert_eq!(std::fs::read_to_string(&file).expect("read file"), updated);
}

#[test]
fn list_prints_complete_commands_and_unknown_kind_exits_3() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("Calc.java");
    let source = "class Calc {\n    int compute() {\n        int a = 12 + 30;\n        return 12 + 30;\n    }\n}\n";
    std::fs::write(&file, source).expect("write fixture");
    let target = range_arg(&file, source, "12 + 30");

    let listed = vlie_command()
        .current_dir(dir.path())
        .args(["refactor", "--list", &target])
        .output()
        .expect("run vlie refactor --list");
    assert_eq!(
        listed.status.code(),
        Some(0),
        "stderr={}",
        String::from_utf8_lossy(&listed.stderr)
    );
    let stdout = String::from_utf8_lossy(&listed.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        vec![
            format!("vlie refactor extract-local-variable {target}"),
            format!("vlie refactor extract-local-variable:all {target}"),
        ]
    );

    // Unknown kind exits 3 and lists what is offered.
    let unknown = vlie_command()
        .current_dir(dir.path())
        .args(["refactor", "refactor.inline", &target])
        .output()
        .expect("run vlie refactor with unknown kind");
    assert_eq!(unknown.status.code(), Some(3));
    let stderr = String::from_utf8_lossy(&unknown.stderr);
    assert!(
        stderr.contains(&format!("vlie refactor extract-local-variable {target}")),
        "stderr missing offered command: {stderr}"
    );
    assert!(
        stderr.contains(&format!(
            "vlie refactor extract-local-variable:all {target}"
        )),
        "stderr missing offered variant: {stderr}"
    );

    // Ambiguous kind when multiple actions share `refactor.extract` also exits 3.
    let ambiguous = vlie_command()
        .current_dir(dir.path())
        .args(["refactor", "refactor.extract", &target])
        .output()
        .expect("run vlie refactor with ambiguous kind");
    assert_eq!(ambiguous.status.code(), Some(3));
    let amb_stderr = String::from_utf8_lossy(&ambiguous.stderr);
    assert!(
        amb_stderr.contains(&format!("vlie refactor extract-local-variable {target}")),
        "{amb_stderr}"
    );
}

#[test]
fn list_and_exit_3_shell_quote_paths_with_spaces_and_preserve_flags() {
    let dir = tempfile::tempdir().expect("tempdir");
    let sub = dir.path().join("my dir");
    std::fs::create_dir_all(&sub).expect("create dir with space");
    let file = sub.join("Calc.java");
    let source = "class Calc {\n    int compute() {\n        return 12 + 30;\n    }\n}\n";
    std::fs::write(&file, source).expect("write fixture");
    let config = dir.path().join("my config.toml");
    std::fs::write(&config, "").expect("write config");
    let rel_target = range_arg(Path::new("my dir/Calc.java"), source, "12 + 30");

    let listed = vlie_command()
        .current_dir(dir.path())
        .args([
            "refactor",
            "--config",
            "my config.toml",
            "--root",
            ".",
            "--no-sync",
            "--list",
            &rel_target,
        ])
        .output()
        .expect("run vlie refactor --list with space path");
    assert_eq!(
        listed.status.code(),
        Some(0),
        "stderr={}",
        String::from_utf8_lossy(&listed.stderr)
    );
    let expected = format!(
        "vlie refactor --config 'my config.toml' --root . --no-sync \
         extract-local-variable '{rel_target}'"
    );
    assert_eq!(String::from_utf8_lossy(&listed.stdout).trim(), expected);

    let unknown = vlie_command()
        .current_dir(dir.path())
        .args([
            "refactor",
            "--config",
            "my config.toml",
            "--root",
            ".",
            "--no-sync",
            "refactor.inline",
            &rel_target,
        ])
        .output()
        .expect("run vlie refactor unknown kind with space path");
    assert_eq!(unknown.status.code(), Some(3));
    let stderr = String::from_utf8_lossy(&unknown.stderr);
    assert!(stderr.contains(&expected), "stderr={stderr}");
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

#[test]
fn change_signature_rewrites_java_and_kotlin_callers_and_refuses_bad_options() {
    let dir = tempfile::tempdir().expect("tempdir");
    let calc_file = dir.path().join("Calc.java");
    let java_caller = dir.path().join("JavaCaller.java");
    let kotlin_caller = dir.path().join("KotlinCaller.kt");

    let calc_src = "public class Calc {\n    public int add(int a, int b) {\n        return a + b;\n    }\n}\n";
    let java_src =
        "public class JavaCaller {\n    int run(Calc c) {\n        return c.add(1, 2);\n    }\n}\n";
    let kotlin_src = "fun callCalc(c: Calc): Int = c.add(3, 4)\n";

    std::fs::write(&calc_file, calc_src).expect("write Calc.java");
    std::fs::write(&java_caller, java_src).expect("write JavaCaller.java");
    std::fs::write(&kotlin_caller, kotlin_src).expect("write KotlinCaller.kt");

    let target = range_arg(&calc_file, calc_src, "add");
    let apply = vlie_command()
        .current_dir(dir.path())
        .args([
            "refactor",
            "change-signature",
            &target,
            "--option",
            "name=sum",
            "--option",
            "parameters=#1 int b, #0 int a, int bonus = 10",
            "--apply",
            "--allow-dirty",
        ])
        .output()
        .expect("run vlie refactor change-signature");
    assert_eq!(
        apply.status.code(),
        Some(0),
        "stderr={}",
        String::from_utf8_lossy(&apply.stderr)
    );

    let updated_calc = std::fs::read_to_string(&calc_file).expect("read Calc.java");
    let updated_java = std::fs::read_to_string(&java_caller).expect("read JavaCaller.java");
    let updated_kotlin = std::fs::read_to_string(&kotlin_caller).expect("read KotlinCaller.kt");

    assert!(
        updated_calc.contains("public int sum(int b, int a, int bonus)"),
        "{updated_calc}"
    );
    assert!(
        updated_java.contains("return c.sum(2, 1, 10);"),
        "{updated_java}"
    );
    assert!(
        updated_kotlin.contains("c.sum(4, 3, 10)"),
        "{updated_kotlin}"
    );

    // Unknown option exits 2 with a message naming the option.
    let updated_target = range_arg(&calc_file, &updated_calc, "sum");
    let unknown = vlie_command()
        .current_dir(dir.path())
        .args([
            "refactor",
            "change-signature",
            &updated_target,
            "--option",
            "bogus=1",
        ])
        .output()
        .expect("run vlie refactor change-signature with unknown option");
    assert_eq!(unknown.status.code(), Some(2));
    let unknown_stderr = String::from_utf8_lossy(&unknown.stderr);
    assert!(
        unknown_stderr.contains("bogus"),
        "stderr must name unknown option: {unknown_stderr}"
    );
    assert_eq!(
        std::fs::read_to_string(&calc_file).expect("read Calc.java"),
        updated_calc
    );

    // Malformed `parameters` exits 2 with a message naming `parameters` and the value.
    let malformed = vlie_command()
        .current_dir(dir.path())
        .args([
            "refactor",
            "change-signature",
            &updated_target,
            "--option",
            "parameters=not_a_param",
        ])
        .output()
        .expect("run vlie refactor change-signature with malformed parameters");
    assert_eq!(malformed.status.code(), Some(2));
    let malformed_stderr = String::from_utf8_lossy(&malformed.stderr);
    assert!(
        malformed_stderr.contains("parameters") && malformed_stderr.contains("not_a_param"),
        "stderr must name `parameters` and value: {malformed_stderr}"
    );
    assert_eq!(
        std::fs::read_to_string(&calc_file).expect("read Calc.java"),
        updated_calc
    );
}
