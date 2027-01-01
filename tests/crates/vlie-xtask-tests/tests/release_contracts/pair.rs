// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_xtask_release::release::pair::*;


    #[test]
    fn a_build_id_is_a_string_that_is_not_empty() {
        assert_eq!(build_id(r#"{"build_id":"a"}"#).as_deref(), Some("a"));
        for json in [r#"{"build_id":""}"#, r#"{"build_id":1}"#, "{}", "vlie"] {
            assert_eq!(build_id(json), None, "{json}");
        }
    }

    #[test]
    fn an_interpreter_or_a_library_makes_a_binary_dynamic() {
        let library = " 0x0000000000000001 (NEEDED)  Shared library: [libc.so.6]";
        let interpreter = "  INTERP         0x000318 0x0000000000000318";
        assert_eq!(dynamic_dependency("  LOAD 0x0", "  (FLAGS_1) PIE"), None);
        assert_eq!(
            dynamic_dependency("  LOAD 0x0", library),
            Some(library.trim())
        );
        assert_eq!(
            dynamic_dependency(interpreter, ""),
            Some(interpreter.trim())
        );
        assert_eq!(dynamic_dependency("  LOAD", "  NEEDEDNESS"), None);
    }
}
