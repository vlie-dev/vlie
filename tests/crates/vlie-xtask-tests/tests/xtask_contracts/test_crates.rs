// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::path::{Path, PathBuf};
    use vlie_xtask::ci::test_crates::*;

    #[test]
    fn a_job_runs_its_part_of_the_archive_or_all_of_it() {
        let arguments = |filter: &str, partition: &str| {
            let args = TestCratesArgs {
                crates: "vlie-cfg-queries".to_owned(),
                archives: PathBuf::from("/archives"),
                filter: filter.to_owned(),
                partition: partition.to_owned(),
            };
            let command = command(Path::new("/repo"), &args, "vlie-cfg-queries");
            assert!(
                command
                    .get_envs()
                    .any(|(name, value)| name == "VLIE_TEST_EXACT_ARCHIVE"
                        && value == Some(std::ffi::OsStr::new("1")))
            );
            let arguments: Vec<_> = command.get_args().map(|a| a.to_string_lossy()).collect();
            arguments.join(" ")
        };
        let all = "nextest run --profile ci --workspace-remap . --archive-file \
                   /archives/nextest-vlie-cfg-queries.tar.zst";
        assert_eq!(arguments("", ""), all);
        assert_eq!(
            arguments("not (test(/bazel/))", "slice:1/3"),
            format!("{all} --filterset not (test(/bazel/)) --partition slice:1/3")
        );
    }
}
