// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Focused public-API tests for source-corpus CLI dispatch, fixture
//! extraction, pin/rejection parsing, and Maven `toolchains.xml` provisioning.

use std::fs;
#[cfg(unix)]
use std::path::Path;
#[cfg(unix)]
use std::process::Command;
use std::process::ExitCode;

use clap::Parser;
use vlie_core::Language;
use vlie_source_conformance_corpus::cli::{
    Cli, Command as CliCommand, finish_check_corpus, run as run_cli,
};
use vlie_source_conformance_corpus::corpus::check_common::{collect_files, extract_project};
use vlie_source_conformance_corpus::corpus::download::ensure_at_pins;
use vlie_source_conformance_corpus::corpus::dump::parse_rejections;
#[cfg(unix)]
use vlie_source_conformance_corpus::corpus::toolchains::JDK_MAJORS;
use vlie_source_conformance_corpus::corpus::toolchains::{Jdk, merge};
use vlie_source_conformance_corpus::corpus::{
    CorpusAction, CorpusArgs, UpstreamSource, run, upstream_sources,
};

#[cfg(unix)]
use crate::support::vlie_corpus_bin;

#[cfg(unix)]
fn setup_stub_mise_and_jdks(root: &Path) -> (std::path::PathBuf, std::ffi::OsString) {
    let installs = root.join("mise-installs");
    for &major in JDK_MAJORS {
        let jdk_dir = installs.join(format!("jdk-{major}"));
        fs::create_dir_all(jdk_dir.join("bin")).unwrap();
        let version = if major == 8 {
            "1.8.0_402".to_owned()
        } else {
            format!("{major}.0.1")
        };
        fs::write(
            jdk_dir.join("release"),
            format!("JAVA_VERSION=\"{version}\"\n"),
        )
        .unwrap();
    }
    fs::create_dir_all(installs.join("gradle-8.14.2")).unwrap();

    let stub_bin = root.join("stub-bin");
    fs::create_dir(&stub_bin).unwrap();
    vlie_test_support::write_executable(
        stub_bin.join("mise"),
        "#!/bin/sh\ncmd=\"$1\"\ntool=\"$2\"\ncase \"$cmd\" in\n  install)\n    exit 0\n    ;;\n  where)\n    case \"$tool\" in\n      java@temurin-*)\n        major=\"${tool#java@temurin-}\"\n        printf '%s/jdk-%s\\n' \"$VLIE_STUB_MISE_ROOT\" \"$major\"\n        exit 0\n        ;;\n      gradle@8.14.2)\n        if [ \"${VLIE_STUB_EMPTY_GRADLE_WHERE:-0}\" = \"1\" ]; then\n          exit 0\n        fi\n        printf '%s/gradle-8.14.2\\n' \"$VLIE_STUB_MISE_ROOT\"\n        exit 0\n        ;;\n    esac\n    ;;\nesac\necho \"unexpected mise args: $*\" >&2\nexit 1\n",
    )
    .unwrap();

    let mut path_entries = vec![stub_bin];
    if let Some(existing) = std::env::var_os("PATH") {
        path_entries.extend(std::env::split_paths(&existing));
    }
    let path_env = std::env::join_paths(path_entries).unwrap();
    (installs, path_env)
}

#[test]
fn cli_run_is_reentrant_and_rejects_unknown_download_language() {
    let cli1 = Cli::try_parse_from(["vlie-corpus", "check-corpus", "--list"]).unwrap();
    let cli2 = Cli::try_parse_from(["vlie-corpus", "check-corpus", "--list"]).unwrap();
    assert_eq!(run_cli(cli1).unwrap(), ExitCode::SUCCESS);
    assert_eq!(run_cli(cli2).unwrap(), ExitCode::SUCCESS);

    let bad = Cli::try_parse_from(["vlie-corpus", "corpus", "download", "unknown"]).unwrap();
    assert!(run_cli(bad).is_err());
}

#[test]
fn finish_check_corpus_propagates_attached_errors_and_logs_detached_exit() {
    let Cli {
        command: CliCommand::CheckCorpus(mut args),
    } = Cli::try_parse_from(["vlie-corpus", "check-corpus", "--list"]).unwrap()
    else {
        unreachable!();
    };

    args.detached_child = false;
    let mut log = Vec::new();
    assert_eq!(
        finish_check_corpus(&args, Ok(0), &mut log).unwrap(),
        ExitCode::from(0)
    );
    assert_eq!(
        finish_check_corpus(&args, Ok(1), &mut log).unwrap(),
        ExitCode::from(1)
    );
    assert!(finish_check_corpus(&args, Err(anyhow::anyhow!("boom")), &mut log).is_err());
    assert!(log.is_empty());

    args.detached_child = true;
    assert_eq!(
        finish_check_corpus(&args, Err(anyhow::anyhow!("detached fail")), &mut log).unwrap(),
        ExitCode::from(1)
    );
    let text = String::from_utf8(log).unwrap();
    assert!(text.contains("Error: detached fail"));
    assert!(text.contains("check-corpus exit: 1"));
}

#[test]
fn upstream_sources_and_run_reject_unknown_language() {
    assert!(upstream_sources("unknown").is_err());
    assert!(
        run(CorpusArgs {
            action: CorpusAction::Download {
                lang: "unknown".into(),
            },
        })
        .is_err()
    );
}

#[test]
fn extract_project_handles_unsupported_extension_and_multifile_bundles() {
    let dir = tempfile::tempdir().unwrap();
    let txt = dir.path().join("notes.txt");
    fs::write(&txt, "hello\n").unwrap();
    let extracted = extract_project(&txt, dir.path());
    assert!(extracted.skipped_reason.is_some());

    let multi = dir.path().join("Multi.java");
    fs::write(
        &multi,
        "// ===== file: lombok.config =====\nconfig.stopBubbling = true\n\
         // ===== file: a/A.java =====\n// MODULE: :a ->\nclass A {}\n\
         // ===== file: b/B.java =====\n// MODULE: :b -> :a\nclass B {}\n",
    )
    .unwrap();
    let proj = extract_project(&multi, dir.path());
    assert!(proj.skipped_reason.is_none());
    assert_eq!(proj.units.len(), 2);

    let kt_bundle = dir.path().join("Bundle.kt");
    fs::write(
        &kt_bundle,
        "// MODULE: m1\n// FILE: a/b:c%d.kt\nfun f() = 1\n// FILE: J.java\nclass J {}\n// FILE: s.kts\nval x = 1\n",
    )
    .unwrap();
    let kproj = extract_project(&kt_bundle, dir.path());
    assert!(kproj.skipped_reason.is_none());
    assert!(kproj.units.iter().any(|u| u.language == Language::Kotlin));
    assert!(kproj.units.iter().any(|u| u.language == Language::Java));

    let kts_only = dir.path().join("OnlyKts.kt");
    fs::write(&kts_only, "// FILE: a.kts\nval x = 1\n").unwrap();
    let kts_proj = extract_project(&kts_only, dir.path());
    assert_eq!(kts_proj.skipped_reason.as_deref(), Some("kts-only-bundle"));

    let sub = dir.path().join("sub");
    fs::create_dir(&sub).unwrap();
    fs::write(sub.join("A.java"), "class A {}\n").unwrap();
    fs::write(sub.join("B.txt"), "x").unwrap();
    assert_eq!(collect_files(&sub, &["java"]).unwrap().len(), 1);
    assert!(collect_files(&dir.path().join("missing"), &["java"]).is_err());
}

#[test]
fn ensure_at_pins_rejects_missing_cache_and_parse_rejections_validates_lines() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    fs::create_dir(&cache).unwrap();

    let source = UpstreamSource {
        repo: "org/empty",
        name: "empty",
        git_ref: "v1",
        commit: "0123456789abcdef0123456789abcdef01234567",
        paths: &["src"],
        extension: "java",
    };
    assert!(ensure_at_pins(&cache, "java", &[source]).is_err());

    assert!(parse_rejections("").unwrap().is_empty());
    let parsed = parse_rejections("java/A.java\t12\tcompiler.err.foo\textra\n").unwrap();
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].path, "java/A.java");
    assert_eq!(parsed[0].position, Some(12));
    assert_eq!(parsed[0].key, "compiler.err.foo\textra");
    let no_pos = parse_rejections("java/B.java\t-\tcompiler.err.bar\n").unwrap();
    assert_eq!(no_pos[0].position, None);
    assert!(parse_rejections("java/B.java\t-1\tcompiler.err.bar\n").is_err());
    assert!(parse_rejections("badline\n").is_err());
}

#[test]
fn toolchains_merge_escapes_xml_ignores_non_jdk_and_expands_namespaced_root() {
    let dir = tempfile::tempdir().unwrap();
    let jdk_home = dir.path().join("jdk&<21>");
    fs::create_dir(&jdk_home).unwrap();
    let jdk = Jdk {
        major: 21,
        vendor: "temurin",
        home: jdk_home,
    };

    let merged = merge(
        Some(r#"<t:toolchains xmlns:t="http://maven.apache.org/TOOLCHAINS/1.1.0"/>"#),
        std::slice::from_ref(&jdk),
        |p| p.exists(),
    )
    .unwrap();
    assert_eq!(merged.added.len(), 1);
    assert!(
        merged.text.contains("jdk&amp;&lt;21&gt;"),
        "{}",
        merged.text
    );
    assert!(merged.text.contains("</t:toolchains>"), "{}", merged.text);

    let existing = r#"<toolchains>
  <toolchain><type>protobuf</type><provides><version>3</version></provides><configuration><protoc>/bin/protoc</protoc></configuration></toolchain>
  <toolchain><type>jdk</type></toolchain>
  <toolchain><type>jdk</type><provides><version>11</version></provides><configuration><jdkHome>/no/such/jdk11</jdkHome></configuration></toolchain>
  <toolchain><type>jdk</type><provides><version>17</version></provides><configuration><jdkHome>/no/such/jdk17</jdkHome></configuration></toolchain>
</toolchains>"#;
    let merged2 = merge(Some(existing), &[jdk.clone(), jdk], |p| p.exists()).unwrap();
    assert_eq!(merged2.stale.len(), 2);
    assert_eq!(merged2.added.len(), 1);
}

#[cfg(unix)]
#[test]
fn corpus_toolchains_rejects_empty_mise_where_stdout() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    fs::create_dir(&home).unwrap();
    let (installs, path_env) = setup_stub_mise_and_jdks(dir.path());

    let output = Command::new(vlie_corpus_bin())
        .args(["corpus", "toolchains"])
        .env("HOME", &home)
        .env("PATH", path_env)
        .env("VLIE_STUB_MISE_ROOT", &installs)
        .env("VLIE_STUB_EMPTY_GRADLE_WHERE", "1")
        .output()
        .expect("run vlie-corpus corpus toolchains");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "empty `mise where` output must fail corpus toolchains; stdout={}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        stderr.contains("returned an empty path"),
        "expected empty-path error on stderr, got:\n{stderr}"
    );
    assert!(
        !home.join(".m2/toolchains.xml").exists(),
        "toolchains.xml must not be written when `mise where` fails"
    );
}

#[cfg(unix)]
#[test]
fn corpus_toolchains_installs_and_merges_maven_toolchains_xml_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let m2 = home.join(".m2");
    fs::create_dir_all(&m2).unwrap();
    let existing_jdk17 = dir.path().join("existing-jdk17");
    fs::create_dir_all(existing_jdk17.join("bin")).unwrap();

    let original = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<toolchains>\n  <toolchain>\n    <type>jdk</type>\n    <provides><version>17</version><vendor>existing</vendor></provides>\n    <configuration><jdkHome>{}</jdkHome></configuration>\n  </toolchain>\n  <toolchain>\n    <type>jdk</type>\n    <provides><version>11</version></provides>\n    <configuration><jdkHome>/no/such/stale-jdk11</jdkHome></configuration>\n  </toolchain>\n</toolchains>\n",
        existing_jdk17.display()
    );
    let toolchains_path = m2.join("toolchains.xml");
    fs::write(&toolchains_path, &original).unwrap();

    let (installs, path_env) = setup_stub_mise_and_jdks(dir.path());
    let output = Command::new(vlie_corpus_bin())
        .args(["corpus", "toolchains"])
        .env("HOME", &home)
        .env("PATH", &path_env)
        .env("VLIE_STUB_MISE_ROOT", &installs)
        .output()
        .expect("run vlie-corpus corpus toolchains");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );

    // Original file was backed up verbatim beside toolchains.xml.
    let backups: Vec<_> = fs::read_dir(&m2)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "bak"))
        .collect();
    assert_eq!(
        backups.len(),
        1,
        "expected one backup file in {}",
        m2.display()
    );
    assert_eq!(fs::read_to_string(&backups[0]).unwrap(), original);

    let updated = fs::read_to_string(&toolchains_path).unwrap();
    roxmltree::Document::parse(&updated).expect("merged toolchains.xml is valid XML");
    for &major in JDK_MAJORS {
        assert!(
            updated.contains(&format!("<version>{major}</version>")),
            "missing version {major} in:\n{updated}"
        );
    }
    // Existing valid JDK 17 was kept without duplicating.
    assert_eq!(updated.matches("<version>17</version>").count(), 1);
    assert!(updated.contains(&existing_jdk17.display().to_string()));
    // New JDK 11 comes before the stale JDK 11 entry, which is preserved.
    let new_11_pos = updated
        .find(&installs.join("jdk-11").display().to_string())
        .expect("new jdk-11 home");
    let stale_11_pos = updated
        .find("/no/such/stale-jdk11")
        .expect("stale jdk-11 preserved");
    assert!(new_11_pos < stale_11_pos);

    // Second run finds every JDK already covered and reports it without error.
    let second = Command::new(vlie_corpus_bin())
        .args(["corpus", "toolchains"])
        .env("HOME", &home)
        .env("PATH", &path_env)
        .env("VLIE_STUB_MISE_ROOT", &installs)
        .output()
        .expect("second corpus toolchains run");
    let second_stdout = String::from_utf8_lossy(&second.stdout);
    assert!(second.status.success(), "{second:?}");
    assert!(
        second_stdout.contains("already names a JDK for every version"),
        "{second_stdout}"
    );
}
