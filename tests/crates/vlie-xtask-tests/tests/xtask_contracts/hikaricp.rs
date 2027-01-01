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
}
