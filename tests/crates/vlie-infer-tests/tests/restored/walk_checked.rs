// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/checked.rs`.

    use vlie_diagnostics::DiagnosticKind;
    use vlie_salsa::TestDb;

    fn add_exception_stubs(db: &mut TestDb) {
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public class Throwable extends Object {}");
        db.add_java("package java.lang; public class Exception extends Throwable {}");
        db.add_java("package java.lang; public class RuntimeException extends Exception {}");
        db.add_java("package java.lang; public class Error extends Throwable {}");
        db.add_java("package java.io; public class IOException extends Exception {}");
    }

    #[test]
    fn deeply_nested_try_blocks_stay_linear() {
        let depth = 80;
        let mut body = String::from("io();");
        for _ in 0..depth {
            body = format!("try {{ {body} }} catch (IOException e) {{ throw e; }}");
        }
        let source = format!(
            "
            import java.io.IOException;
            class Use {{
                void io() throws IOException {{}}
                void f() throws IOException {{
                    {body}
                }}
            }}
            "
        );
        let (mut db, sf) = TestDb::single_java(&source);
        add_exception_stubs(&mut db);
        db.seal_workspace();
        let diags = crate::infer_compat::type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                DiagnosticKind::UnreportedCheckedException
                    | DiagnosticKind::ExceptionNeverThrownInTry
            )),
            "nested try blocks with matching throws must stay clean: {diags:?}"
        );
    }
