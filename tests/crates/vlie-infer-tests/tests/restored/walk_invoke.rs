// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/invoke.rs`.

    use vlie_diagnostics::DiagnosticKind;
    use vlie_salsa::TestDb;

    #[test]
    fn nullable_function_type_with_error_never_prints_error_in_unsafe_invoke() {
        let mut db = TestDb::new();
        let (sf, _) = db.add_kotlin(
            "fun caller(f: ((Missing) -> Unit)?) {
                 f()
             }",
        );
        db.seal_workspace();
        let diags = crate::infer_compat::type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::KUnsafeImplicitInvokeCall),
            "nullable function type containing unresolved type must not emit K12006 with <error>: {diags:?}"
        );
    }

    #[test]
    fn typealias_receiver_function_value_works_on_receiver_and_bare_call() {
        let mut db = TestDb::new();
        let (sf, _) = db.add_kotlin(
            "class A
             typealias Action = A.() -> A
             fun receiverCall(a: A, action: Action): A = a.action()
             fun bareCall(a: A, action: Action): A = action(a)
             fun A.implicitReceiver(action: Action): A = action()",
        );
        db.seal_workspace();
        let diags = crate::infer_compat::type_diagnostics(db.db(), sf);
        assert!(
            diags.is_empty(),
            "typealias receiver-function value should resolve on receiver and bare calls: {diags:?}"
        );
    }

    #[test]
    fn nullable_bounded_type_param_receiver_function_value_reports_unsafe_call() {
        let mut db = TestDb::new();
        let (sf, _) = db.add_kotlin(
            "class A
             fun <T : A?> bounded(x: T, f: A.() -> Unit) {
                 x.f()
             }
             fun <T> unbounded(x: T, f: Any.() -> Unit) {
                 x.f()
             }",
        );
        db.seal_workspace();
        let diags = crate::infer_compat::type_diagnostics(db.db(), sf);
        let unsafe_calls: Vec<_> = diags
            .iter()
            .filter(|d| d.kind == DiagnosticKind::KUnsafeCall)
            .collect();
        assert_eq!(
            unsafe_calls.len(),
            2,
            "expected K12004 for both nullable-bounded <T : A?> and unbounded <T> receiver-function values: {diags:?}"
        );
    }
