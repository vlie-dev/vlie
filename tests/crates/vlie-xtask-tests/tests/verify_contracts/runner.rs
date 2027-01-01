// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) mod cases {
    use std::path::Path;
    use vlie_xtask_verify::verify::runner::step_command;

    /// Left over in a shell, one would limit a full run to a few fixtures, and
    /// the other would write what a gold test finds over its gold.
    #[test]
    fn a_step_does_not_inherit_what_changes_its_verdict() {
        let inherited = |envs: &[(&str, String)]| {
            let command = step_command(Path::new("/repo"), "cargo", &[], envs);
            ["VLIE_GOLD_ONLY", "UPDATE_EXPECT"].map(|name| {
                let set = command.get_envs().find(|(key, _)| *key == name);
                set.map(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
            })
        };
        assert_eq!(inherited(&[]), [Some(None), Some(None)]);
        assert_eq!(
            inherited(&[("VLIE_GOLD_ONLY", "/list".to_owned())]),
            [Some(Some("/list".to_owned())), Some(None)]
        );
    }
}
