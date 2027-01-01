// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/assign_plugin.rs`.

    use crate::infer_compat::walk::assign_plugin::binary_annotation_matches_in_view;
    use vlie_def::ClassViewKey;
    use vlie_salsa::TestDb;

    #[test]
    fn binary_annotation_matches_distinguishes_nested_from_literal_dollar() {
        let mut fixture = TestDb::new();
        let (_, file) = fixture.add_kotlin(
            "package p\n\
             annotation class `Ann$V1`\n\
             class Outer { annotation class NestedAnn }\n\
             class `Outer$1` { annotation class `Inner$2` }\n",
        );
        fixture.seal_workspace();
        let db = fixture.db();
        let view = ClassViewKey::of_file(db, file);

        // Exact match fast path.
        assert!(binary_annotation_matches_in_view(
            db, view, "p.Ann", "p.Ann"
        ));
        assert!(!binary_annotation_matches_in_view(
            db, view, "p.Ann", "p.Other"
        ));

        // Top-level annotation with literal `$` must not collide with dotted path.
        assert!(binary_annotation_matches_in_view(
            db, view, "p.Ann$V1", "p.Ann$V1"
        ));
        assert!(!binary_annotation_matches_in_view(
            db, view, "p.Ann$V1", "p.Ann.V1"
        ));

        // Nested annotation matches canonical dotted FQN.
        assert!(binary_annotation_matches_in_view(
            db,
            view,
            "p.Outer$NestedAnn",
            "p.Outer.NestedAnn"
        ));

        // Nested annotation where both segments contain literal `$`.
        assert!(binary_annotation_matches_in_view(
            db,
            view,
            "p.Outer$1$Inner$2",
            "p.Outer$1.Inner$2"
        ));
        assert!(!binary_annotation_matches_in_view(
            db,
            view,
            "p.Outer$1$Inner$2",
            "p.Outer.1.Inner.2"
        ));

        // Unresolved annotation falls back to `$` -> `.` replacement.
        assert!(binary_annotation_matches_in_view(
            db,
            view,
            "missing.Outer$Inner",
            "missing.Outer.Inner"
        ));
    }
