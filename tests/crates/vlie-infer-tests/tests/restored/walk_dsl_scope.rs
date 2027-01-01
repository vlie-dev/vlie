// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/dsl_scope.rs`.

    use vlie_diagnostics::DiagnosticKind;
    use vlie_salsa::TestDb;

    #[test]
    fn dsl_marker_hides_outer_member_extension_operator_and_property() {
        let mut db = TestDb::new();
        db.add_kotlin("package kotlin\nannotation class DslMarker");
        let (sf, _) = db.add_kotlin(
            "@DslMarker
            annotation class MyDsl

            @MyDsl
            class Outer {
                operator fun String.unaryPlus() {}
                val String.tag: Int get() = 1
                fun inner(block: Inner.() -> Unit) {}
            }

            @MyDsl
            class Inner

            fun build(block: Outer.() -> Unit) {}

            fun test() {
                build {
                    inner {
                        +\"text\"
                        val n = \"text\".tag
                    }
                }
            }",
        );
        db.seal_workspace();
        let diags = crate::infer_compat::type_diagnostics(db.db(), sf);
        let unresolved: Vec<_> = diags
            .iter()
            .filter(|d| d.kind == DiagnosticKind::KUnresolvedReference)
            .map(|d| d.args.first().map(|s| s.as_str()).unwrap_or(""))
            .collect();
        assert!(
            unresolved.contains(&"unaryPlus"),
            "expected K06004 on outer member extension unary operator `+\"text\"`: {diags:?}"
        );
        assert!(
            unresolved.contains(&"tag"),
            "expected K06004 on outer member extension property `\"text\".tag`: {diags:?}"
        );
    }
