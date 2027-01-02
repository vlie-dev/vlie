// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::path::{Path, PathBuf};

use vlie_binary_archives::jdk::{detect_jdk_with_runner, java_home_macos_at};
use vlie_core::ProcessOutput;
use vlie_test_mocks::MockProcessRunner;

#[test]
fn java_home_macos_at_reads_runner_output() {
    let tool = Path::new("/usr/libexec/java_home");

    let ok_runner = MockProcessRunner::new();
    ok_runner.script_ok(
        tool,
        ProcessOutput {
            success: true,
            code: Some(0),
            stdout: b"  /Library/Java/JavaVirtualMachines/jdk-21.jdk/Contents/Home\n".to_vec(),
            stderr: Vec::new(),
        },
    );
    assert_eq!(
        java_home_macos_at(tool, &ok_runner),
        Some(PathBuf::from(
            "/Library/Java/JavaVirtualMachines/jdk-21.jdk/Contents/Home"
        ))
    );
    let recorded = ok_runner.recorded_requests();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].program, tool);

    let fail_runner = MockProcessRunner::new();
    fail_runner.script_ok(
        tool,
        ProcessOutput {
            success: false,
            code: Some(1),
            stdout: b"/ignored\n".to_vec(),
            stderr: Vec::new(),
        },
    );
    assert_eq!(java_home_macos_at(tool, &fail_runner), None);

    let empty_runner = MockProcessRunner::new();
    empty_runner.script_ok(
        tool,
        ProcessOutput {
            success: true,
            code: Some(0),
            stdout: b"   \n\t ".to_vec(),
            stderr: Vec::new(),
        },
    );
    assert_eq!(java_home_macos_at(tool, &empty_runner), None);

    let invalid_utf8_runner = MockProcessRunner::new();
    invalid_utf8_runner.script_ok(
        tool,
        ProcessOutput {
            success: true,
            code: Some(0),
            stdout: vec![0xFF, 0xFE],
            stderr: Vec::new(),
        },
    );
    assert_eq!(java_home_macos_at(tool, &invalid_utf8_runner), None);

    let err_runner = MockProcessRunner::new();
    err_runner.script_err(tool, io::ErrorKind::NotFound, "missing java_home");
    assert_eq!(java_home_macos_at(tool, &err_runner), None);

    // `detect_jdk_with_runner` completes without spawning a real helper when
    // given a mocked runner.
    let _ = detect_jdk_with_runner(&err_runner);
}

fn minimal_class_bytes(internal_name: &str) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0xCAFE_BABEu32.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&52u16.to_be_bytes());
    out.extend_from_slice(&5u16.to_be_bytes());
    out.push(7);
    out.extend_from_slice(&2u16.to_be_bytes());
    out.push(1);
    out.extend_from_slice(&(internal_name.len() as u16).to_be_bytes());
    out.extend_from_slice(internal_name.as_bytes());
    out.push(7);
    out.extend_from_slice(&4u16.to_be_bytes());
    let obj = b"java/lang/Object";
    out.push(1);
    out.extend_from_slice(&(obj.len() as u16).to_be_bytes());
    out.extend_from_slice(obj);
    out.extend_from_slice(&0x0021u16.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&3u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out
}

#[test]
fn kotlin_stdlib_validates_names_and_inspects_archive_availability() {
    use std::fs::File;
    use std::io::Write as _;
    use vlie_binary_archives::kotlin_stdlib::{
        StdlibAvailability, detect_kotlin_stdlib_in, inspect_kotlin_stdlib, is_stdlib_jar,
        open_kotlin_stdlib,
    };

    assert!(is_stdlib_jar("kotlin-stdlib.jar"));
    assert!(is_stdlib_jar("kotlin-stdlib-2.1.0.jar"));
    for rejected in [
        "kotlin-stdlib-.jar",
        "kotlin-stdlib-..jar",
        "kotlin-stdlib-1..2.jar",
        "kotlin-stdlib-.1.jar",
        "kotlin-stdlib-1..jar",
        "kotlin-stdlib-sources.jar",
        "kotlin-stdlib-jdk8.jar",
        "kotlin-stdlib-common.jar",
        "kotlin-stdlib-js.jar",
        "kotlin-stdlib-2.1.0-sources.jar",
        "kotlin-stdlib-2.1.0-RC.jar",
        "kotlin-stdlib.zip",
        "other-2.1.0.jar",
        "kotlin-stdlib-999999999999999999999999999999.jar",
        "kotlin-stdlib-2.999999999999999999999999999999.jar",
        "kotlin-stdlib-2..0.jar",
        "kotlin-stdlib-+2.0.jar",
    ] {
        assert!(!is_stdlib_jar(rejected), "{rejected} must be rejected");
    }

    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        inspect_kotlin_stdlib(&dir.path().join("nope.jar")),
        StdlibAvailability::Missing
    );
    assert!(open_kotlin_stdlib(&dir.path().join("nope.jar")).is_none());
    assert_eq!(
        inspect_kotlin_stdlib(dir.path()),
        StdlibAvailability::Unusable
    );

    let corrupt = dir.path().join("corrupt.jar");
    std::fs::write(&corrupt, b"not a zip").unwrap();
    assert_eq!(
        inspect_kotlin_stdlib(&corrupt),
        StdlibAvailability::Unusable
    );

    let write_jar = |name: &str, entry: &str, bytes: &[u8]| {
        let path = dir.path().join(name);
        let mut w = zip::ZipWriter::new(File::create(&path).unwrap());
        w.start_file(entry, zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(bytes).unwrap();
        w.finish().unwrap();
        path
    };
    let no_unit = write_jar(
        "no-unit.jar",
        "kotlin/Any.class",
        &minimal_class_bytes("kotlin/Any"),
    );
    assert_eq!(
        inspect_kotlin_stdlib(&no_unit),
        StdlibAvailability::Unusable
    );

    let wrong_fqn = write_jar(
        "wrong-fqn.jar",
        "kotlin/Unit.class",
        &minimal_class_bytes("kotlin/Other"),
    );
    assert_eq!(
        inspect_kotlin_stdlib(&wrong_fqn),
        StdlibAvailability::Unusable
    );

    let huge = write_jar("huge.jar", "kotlin/Unit.class", &vec![0u8; 65 * 1024]);
    assert_eq!(inspect_kotlin_stdlib(&huge), StdlibAvailability::Unusable);

    let valid = write_jar(
        "kotlin-stdlib-2.1.0.jar",
        "kotlin/Unit.class",
        &minimal_class_bytes("kotlin/Unit"),
    );
    assert_eq!(inspect_kotlin_stdlib(&valid), StdlibAvailability::Readable);
    assert!(open_kotlin_stdlib(&valid).is_some());

    // Validated version parsing rejects overflowing/malformed components and
    // `detect_kotlin_stdlib_in` enforces override -> home -> kotlinc -> bounded roots.
    let home = dir.path().join("kotlin_home");
    let home_lib = home.join("lib");
    std::fs::create_dir_all(&home_lib).unwrap();
    for jar in [
        "kotlin-stdlib.jar",
        "kotlin-stdlib-2.2.0.jar",
        "kotlin-stdlib-2.10.0.jar",
        "kotlin-stdlib-2.9.1.jar",
        "kotlin-stdlib-999999999999999999999999999999.jar",
        "kotlin-stdlib-2.0.21-sources.jar",
    ] {
        std::fs::write(home_lib.join(jar), b"stub").unwrap();
    }
    assert_eq!(
        detect_kotlin_stdlib_in(Some(&valid), Some(&home), None, &[]),
        Some(valid.clone())
    );
    assert_eq!(
        detect_kotlin_stdlib_in(None, Some(&home), None, &[]),
        Some(home_lib.join("kotlin-stdlib-2.10.0.jar"))
    );
    let fake_bin = home.join("bin/kotlinc");
    std::fs::create_dir_all(fake_bin.parent().unwrap()).unwrap();
    std::fs::write(&fake_bin, b"").unwrap();
    assert_eq!(
        detect_kotlin_stdlib_in(None, None, Some(&fake_bin), &[]),
        Some(home_lib.join("kotlin-stdlib-2.10.0.jar"))
    );
    let tree_dir = dir.path().join("tree");
    std::fs::create_dir_all(tree_dir.join("b_dir")).unwrap();
    std::fs::create_dir_all(tree_dir.join("a_dir/nested")).unwrap();
    std::fs::create_dir_all(tree_dir.join("a_dir/d2/d3/d4/d5")).unwrap();
    std::fs::write(tree_dir.join("b_dir/kotlin-stdlib-2.0.0.jar"), b"stub").unwrap();
    std::fs::write(
        tree_dir.join("a_dir/nested/kotlin-stdlib-2.1.0.jar"),
        b"stub",
    )
    .unwrap();
    std::fs::write(
        tree_dir.join("a_dir/d2/d3/d4/d5/kotlin-stdlib-9.0.0.jar"),
        b"stub",
    )
    .unwrap();
    assert_eq!(
        detect_kotlin_stdlib_in(None, None, None, &[tree_dir.as_path()]),
        Some(tree_dir.join("a_dir/nested/kotlin-stdlib-2.1.0.jar"))
    );
    let deep_only = dir.path().join("deep_only");
    std::fs::create_dir_all(deep_only.join("1/2/3/4/5")).unwrap();
    std::fs::write(deep_only.join("1/2/3/4/5/kotlin-stdlib-2.1.0.jar"), b"stub").unwrap();
    assert_eq!(
        detect_kotlin_stdlib_in(None, None, None, &[deep_only.as_path()]),
        None
    );
}
