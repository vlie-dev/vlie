// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
    use vlie_salsa::TestDb;

    use vlie_hir_queries::java_body_class_signatures;

    #[test]
    fn java_body_class_signatures_preserves_parameterized_outer_qualifier() {
        let source = "\
class Outer<T> {
    class Inner {}
    void m() {
        class Local {
            Outer<String>.Inner f;
        }
    }
}
";
        let (mut db, sf) = TestDb::single_java(source);
        db.seal_workspace();
        let sigs = java_body_class_signatures(db.db(), sf);
        assert_eq!(sigs.len(), 1);
        let paths: Vec<Vec<&str>> = sigs[0]
            .1
            .iter()
            .map(|sig| sig.names.iter().map(SmolStr::as_str).collect())
            .collect();
        assert!(
            paths.contains(&vec!["Outer", "Inner"]),
            "expected Outer.Inner in {paths:?}"
        );
        assert!(
            paths.contains(&vec!["String"]),
            "expected type argument String in {paths:?}"
        );
    }
