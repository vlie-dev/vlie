// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::process::{ExitStatus, Output};
    use vlie_sync_core::tool::found_no_jvm;

    fn output(stdout: &str, stderr: &str) -> Output {
        Output {
            status: ExitStatus::default(),
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
        }
    }

    /// REQ-1131: every launcher's words for a missing JVM mean no JVM.
    #[test]
    fn a_launcher_without_a_jvm_means_no_jvm() {
        assert!(!found_no_jvm(&output("", "BUILD FAILED\n")));
        for message in [
            "ERROR: JAVA_HOME is not set and no 'java' command could be found in your PATH.",
            "ERROR: JAVA_HOME is set to an invalid directory: /nowhere",
            "The JAVA_HOME environment variable is not defined correctly,",
            "Error: JAVA_HOME is not defined correctly.",
            "Error: JAVA_HOME not found in your environment.",
            "java.lang.IllegalStateException: Could not get value for Environment.JAVA_HOME",
            "The operation couldn’t be completed. Unable to locate a Java Runtime.",
            "No Java runtime present, requesting install.",
        ] {
            assert!(found_no_jvm(&output("", message)), "{message}");
        }
    }
}

#[test]
fn disk_and_memory_wrapper_sources_agree_on_regular_candidates() {
    use vlie_project_model::BuildSystem;
    use vlie_sync_core::tool::{DiskWrapperSource, WrapperSource, find_wrapper_from};
    use vlie_test_mocks::MemoryWorkspaceSource;

    let dir = tempfile::tempdir().unwrap();
    let root =
        vlie_project_model::trust::strip_verbatim_prefix(&dir.path().canonicalize().unwrap());
    let mut memory = MemoryWorkspaceSource::new(&root);
    let filename = if cfg!(windows) {
        "gradlew.bat"
    } else {
        "gradlew"
    };
    let candidate = root.join(filename);
    std::fs::create_dir(&candidate).unwrap();
    memory.directory(&candidate);
    for source in [&DiskWrapperSource as &dyn WrapperSource, &memory] {
        assert_eq!(
            find_wrapper_from(&root, BuildSystem::Gradle, source).unwrap(),
            None
        );
    }
    std::fs::remove_dir(&candidate).unwrap();
    std::fs::write(&candidate, "wrapper").unwrap();
    memory.file(&candidate, "wrapper");
    for source in [&DiskWrapperSource as &dyn WrapperSource, &memory] {
        assert_eq!(
            find_wrapper_from(&root, BuildSystem::Gradle, source).unwrap(),
            Some(candidate.clone())
        );
        assert_eq!(
            find_wrapper_from(&root, BuildSystem::Maven, source).unwrap(),
            None
        );
    }
}
