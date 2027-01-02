// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_core::Language;
use vlie_hir_queries::{DefKind, MemberId};
use vlie_ide_symbol_queries::implementation::{ChangedMethod, collide};
use vlie_ide_symbol_queries::moniker::param_type_refs;
use vlie_ide_symbol_queries::navigation::symbol_view;
use vlie_ide_symbol_queries::symbol_at;
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_test_mocks::TestDb;

fn member<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    text: &str,
    position: usize,
) -> MemberId<'db> {
    let at = TextSize::of(&text[..text.match_indices("take(").nth(position).unwrap().0]);
    let DefKind::Function(member) = symbol_at(db, file, at).unwrap() else {
        panic!("expected a method");
    };
    member
}

#[test]
fn changed_method_checks_ancestors_and_descendants_with_projected_signatures() {
    for (language, text) in [
        (
            Language::Java,
            "class Base { void take(int x) {} } class Child extends Base { void take(long x) {} } class Separate { void take(int x) {} }",
        ),
        (
            Language::Kotlin,
            "open class Base { open fun take(x: Int) {} }\nclass Child : Base() { fun take(x: Long) {} }\nclass Separate { fun take(x: Int) {} }",
        ),
    ] {
        let mut fixture = TestDb::new();
        let (file, _) = fixture.add_file_lang(text, language);
        fixture.seal_workspace();
        let db = fixture.db();
        let view = symbol_view(db, file);
        let base = member(db, file, text, 0);
        let child = member(db, file, text, 1);
        let separate = member(db, file, text, 2);
        let base_types = [param_type_refs(db, view, base.owner, base.index)];
        let child_types = [param_type_refs(db, view, child.owner, child.index)];
        let separate_types = [param_type_refs(db, view, separate.owner, separate.index)];
        assert!(!collide(db, view, child, base));
        assert!(!ChangedMethod::new(db, view, child, &child_types).collides(
            view,
            base,
            &base_types
        ));
        assert!(ChangedMethod::new(db, view, child, &base_types).collides(view, base, &base_types));
        assert!(ChangedMethod::new(db, view, base, &child_types).collides(
            view,
            child,
            &child_types
        ));
        assert!(!ChangedMethod::new(db, view, base, &base_types).collides(
            view,
            separate,
            &separate_types
        ));
        let projected = [child_types[0].clone(), base_types[0].clone()];
        assert!(ChangedMethod::new(db, view, child, &projected).collides(view, base, &base_types));
    }
}

#[test]
fn changed_method_checks_joining_subtypes_but_not_unrelated_interfaces() {
    for (language, text) in [
        (
            Language::Java,
            "interface Left { void take(int x); } interface Right { void take(long x); } abstract class Both implements Left, Right {} interface Separate { void take(long x); }",
        ),
        (
            Language::Kotlin,
            "interface Left { fun take(x: Int) }\ninterface Right { fun take(x: Long) }\nabstract class Both : Left, Right\ninterface Separate { fun take(x: Long) }",
        ),
    ] {
        let mut fixture = TestDb::new();
        let (file, _) = fixture.add_file_lang(text, language);
        fixture.seal_workspace();
        let db = fixture.db();
        let view = symbol_view(db, file);
        let left = member(db, file, text, 0);
        let right = member(db, file, text, 1);
        let separate = member(db, file, text, 2);
        let left_types = [param_type_refs(db, view, left.owner, left.index)];
        let right_types = [param_type_refs(db, view, right.owner, right.index)];
        let unchanged = ChangedMethod::new(db, view, left, &left_types);
        assert!(!unchanged.collides(view, right, &right_types));
        let changed = ChangedMethod::new(db, view, left, &right_types);
        assert!(changed.collides(view, right, &right_types));
        assert!(!changed.collides(view, separate, &right_types));
        assert!(changed.collides(view, right, &right_types));
    }
}
