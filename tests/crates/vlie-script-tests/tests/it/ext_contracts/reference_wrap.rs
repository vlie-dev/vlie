// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_script::api::wrap;

    #[test]
    fn a_wrapped_line_keeps_each_code_span_whole() {
        let mut out = String::new();
        let span = "`workspace.files(glob: str = \"**\", limit: int = 1000)`";
        let text = format!("The call {span} lists files, in path order, {span} too.");
        wrap(&mut out, "- ", &text);
        assert_eq!(
            out,
            format!("- The call {span} lists\n  files, in path order,\n  {span} too.\n")
        );
    }
}
