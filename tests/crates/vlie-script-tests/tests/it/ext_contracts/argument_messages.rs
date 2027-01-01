// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_script::arguments::ambiguous_target_message;

    #[test]
    fn ambiguous_target_message_omits_examples_when_targets_empty() {
        assert_eq!(
            ambiguous_target_message("A", 2, &[]),
            "`A` selects 2 declarations"
        );
        assert_eq!(
            ambiguous_target_message("A", 2, &["`p.A`".to_owned(), "`q.A`".to_owned()]),
            "`A` selects 2 declarations, such as `p.A`, `q.A`"
        );
    }
}
