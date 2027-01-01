// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_xtask_release::release::installer_smoke::*;


    #[test]
    fn installers_smoke_repository_prefers_the_argument_then_the_workflow() {
        let some = |name: &str| Some(name.to_owned());
        for (argument, workflow, expected) in [
            (some("me/fork"), some("other/vlie"), "me/fork"),
            (None, some("other/vlie"), "other/vlie"),
            (None, some(""), "vlie-dev/vlie"),
            (None, None, "vlie-dev/vlie"),
        ] {
            assert_eq!(repository(argument, workflow).unwrap(), expected);
        }
    }
}
