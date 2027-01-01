// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) mod cases {
    use vlie_xtask_verify::codegen::{Mode, reformat, run};
    use vlie_xtask_core::workspace::workspace_root;

    /// REQ-9462: the committed typed AST matches a fresh run on the current
    /// grammars, so a grammar edit can't land without its regeneration.
    #[test]
    fn generated_ast_is_up_to_date() {
        if let Err(e) = run(Mode::Check) {
            panic!("{e:#}");
        }
    }

    #[test]
    fn a_rejected_source_gives_the_message_of_rustfmt() {
        let root = workspace_root().expect("workspace root");
        let error = reformat(&root, "fn (")
            .expect_err("no Rust source")
            .to_string();
        assert!(error.contains("rustfmt failed to format"), "{error}");
        assert!(error.contains("<stdin>:1:5"), "{error}");
    }

    /// `rustfmt` reads the configuration nearest to the directory it runs in,
    /// so the output would depend on where codegen was started.
    #[test]
    fn the_checkout_formats_the_output_not_the_callers_directory() {
        let checkout = tempfile::tempdir().expect("a scratch directory");
        let root = workspace_root().expect("workspace root");
        let toolchain = "rust-toolchain.toml";
        std::fs::copy(root.join(toolchain), checkout.path().join(toolchain)).expect("a toolchain");
        std::fs::write(checkout.path().join("rustfmt.toml"), "hard_tabs = true\n")
            .expect("a configuration");
        let formatted = reformat(checkout.path(), "fn f() { g() }").expect("formatted source");
        assert_eq!(formatted, "fn f() {\n\tg()\n}\n");
    }
}
