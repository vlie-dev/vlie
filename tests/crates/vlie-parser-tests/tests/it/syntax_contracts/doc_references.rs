// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_documentation_comment::reference::{check_module, tokens};

    #[test]
    fn tokens_in_long_unicode_reference_keep_character_offsets() {
        let written = "é.".repeat(4096) + "名";
        let tokens = tokens(&written);
        assert_eq!(tokens.len(), 8193);
        for (index, (_, at)) in tokens.iter().enumerate() {
            assert_eq!(*at, index);
        }
        assert!(check_module(&written.chars().collect::<Vec<_>>(), 0, 8193).is_ok());
    }
}
