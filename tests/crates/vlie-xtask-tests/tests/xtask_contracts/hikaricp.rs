// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::path::Path;
    use vlie_xtask::ci::hikaricp::*;

    #[test]
    fn a_repeated_attempt_asks_the_mirror() {
        let maven = |attempt| {
            let command = command(Path::new("corpus"), attempt, Path::new("/tmp/mirror.xml"));
            let mut variables = command.get_envs();
            variables
                .find_map(|(name, value)| (name == "MAVEN_ARGS").then(|| value.unwrap().to_owned()))
        };
        assert_eq!(maven(1), None);
        for attempt in [2, 3] {
            assert_eq!(maven(attempt).unwrap(), "--settings=/tmp/mirror.xml");
        }
    }

    #[test]
    fn preparation_retries_until_both_command_and_model_succeed() {
        use std::time::Duration;
        use vlie_test_mocks::xtask_effects::MemoryFileSystem;
        use vlie_xtask_core::filesystem::ReadFileSystem;

        let root = Path::new("repo");
        let model = root.join("tests/.cache/check-corpus/hikaricp/.vlie/project.json");
        let settings = Path::new("scratch/mirror.xml");
        let mut files = MemoryFileSystem::default();
        files.put_directory("scratch");
        files.put_directory(model.parent().unwrap());
        let mut attempts = 0;
        let mut waits = Vec::new();
        prepare(
            &mut files,
            root,
            Path::new("corpus"),
            settings,
            |files, command| {
                attempts += 1;
                assert_eq!(command.get_current_dir(), Some(root));
                assert_eq!(
                    command.get_args().collect::<Vec<_>>(),
                    ["check-corpus", "--project", "hikaricp", "--prepare"]
                );
                if attempts == 3 {
                    files.write(&model, b"{}")?;
                }
                Ok(attempts != 1)
            },
            |delay| waits.push(delay),
        )
        .unwrap();
        assert_eq!(attempts, 3);
        assert_eq!(waits, [Duration::from_secs(15), Duration::from_secs(30)]);
        assert!(
            files
                .read_text(settings)
                .unwrap()
                .contains("central-google")
        );
        prepare(
            &mut files,
            root,
            Path::new("corpus"),
            settings,
            |_, _| panic!("already prepared"),
            |_| panic!("already prepared"),
        )
        .unwrap();
    }

    #[test]
    fn preparation_stops_after_three_missing_models_or_an_effect_error() {
        use std::io::ErrorKind;
        use std::time::Duration;
        use vlie_test_mocks::xtask_effects::{FileOperation, MemoryFileSystem};
        let mut files = MemoryFileSystem::default();
        files.put_directory("scratch");
        let mut attempts = 0;
        let mut waits = Vec::new();
        let root = Path::new("repo");
        let settings = Path::new("scratch/mirror.xml");
        assert!(
            prepare(
                &mut files,
                root,
                Path::new("corpus"),
                settings,
                |_, _| {
                    attempts += 1;
                    Ok(true)
                },
                |delay| waits.push(delay)
            )
            .is_err()
        );
        assert_eq!(attempts, 3);
        assert_eq!(waits, [Duration::from_secs(15), Duration::from_secs(30)]);
        assert!(
            prepare(
                &mut files,
                root,
                Path::new("corpus"),
                settings,
                |_, _| anyhow::bail!("spawn failed"),
                |_| panic!("spawn failure is final")
            )
            .is_err()
        );
        files.set_failure(FileOperation::Write, settings, ErrorKind::PermissionDenied);
        assert!(
            prepare(
                &mut files,
                root,
                Path::new("corpus"),
                settings,
                |_, _| panic!("settings write failed"),
                |_| panic!("settings write failed")
            )
            .is_err()
        );
    }
}
