// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Organize imports' missing imports and on-demand thresholds, and the
//! expand-import rewrites, applied to real diagnostics and re-analyzed
//! (`REQ-3313`, `REQ-9802`, `REQ-9934`).

use std::num::NonZeroU16;

use rowan::TextRange;
use vlie_diagnostics::{Diagnostic, Severity};
use vlie_salsa::{AvailabilityLevel, Language, SourceFile};
use vlie_test_mocks::TestDb;

use vlie_ide_edit::formatting::{FormatOptions, ImportLayout};
use vlie_ide_edit::transaction::apply;
use {
    vlie_ide_code_actions::code_actions::{code_actions, compute_code_action},
    vlie_ide_edit::code_action_api::{CodeAction, CodeActionKind},
};

/// A workspace whose first file is `main`, at `m/Main.java`.
struct Workspace {
    db: TestDb,
    main: SourceFile,
}

/// The package annotation `p.Marker`.
const MARKER: (&str, &str) = ("p/Marker.java", "package p; public @interface Marker {}");

impl Workspace {
    fn new(main: &str, others: &[(&str, &str)]) -> Self {
        Self::at("m/Main.java", main, others)
    }

    /// A workspace whose first file is `main`, at `path`.
    fn at(path: &str, main: &str, others: &[(&str, &str)]) -> Self {
        let mut db = TestDb::new();
        let file = db.add_file_at(path, main, Language::Java).0;
        for (path, text) in others {
            db.add_file_at(path, text, Language::Java);
        }
        db.seal_workspace();
        Self { db, main: file }
    }

    fn diagnostics(&self) -> Vec<Diagnostic> {
        let report = vlie_analysis::compute_file_diagnostics(
            self.db.db(),
            self.main,
            AvailabilityLevel::FullSemantic,
        );
        assert!(!report.partial);
        report.diagnostics.to_vec()
    }

    fn errors(&self) -> Vec<Diagnostic> {
        let db = self.db.db();
        let id = self.main.file_id(db);
        self.diagnostics()
            .into_iter()
            .filter(|d| vlie_salsa::diagnostic_level(db, id, d.kind) == Severity::Error)
            .collect()
    }

    fn actions(
        &self,
        kind: CodeActionKind,
        range: Option<TextRange>,
        layout: ImportLayout,
    ) -> Vec<CodeAction> {
        let shown = self.diagnostics();
        code_actions(
            self.db.db(),
            self.main,
            range,
            &[],
            &shown,
            &|wanted| wanted == kind,
            &|| layout,
        )
    }

    fn applied(&self, action: &CodeAction, layout: ImportLayout) -> String {
        let db = self.db.db();
        let options = FormatOptions::default().with_imports(layout);
        let transaction = compute_code_action(db, self.main, &action.data, &options).unwrap();
        apply(self.main.content(db), &transaction.file_edits[0].edits)
    }

    /// The text organizing leaves, or `None` when it offers nothing.
    fn organized(&self, layout: ImportLayout) -> Option<String> {
        let actions = self.actions(CodeActionKind::OrganizeImports, None, layout);
        actions.first().map(|action| self.applied(action, layout))
    }

    /// The text the rewrite titled `title` at `needle` leaves.
    fn rewritten(&self, needle: &str, title: &str) -> Option<String> {
        let layout = ImportLayout::default();
        let text = self.main.content(self.db.db());
        let at = u32::try_from(text.find(needle).unwrap()).unwrap();
        let range = Some(TextRange::empty(at.into()));
        self.actions(CodeActionKind::Rewrite, range, layout)
            .iter()
            .find(|action| action.title == title)
            .map(|action| self.applied(action, layout))
    }
}

fn thresholds(types: u16, statics: u16) -> ImportLayout {
    ImportLayout::default().with_thresholds(NonZeroU16::new(types), NonZeroU16::new(statics))
}

/// The package `p` with the classes `A` to `E`.
const FIVE: [(&str, &str); 5] = [
    ("p/A.java", "package p; public class A {}"),
    ("p/B.java", "package p; public class B {}"),
    ("p/C.java", "package p; public class C {}"),
    ("p/D.java", "package p; public class D {}"),
    ("p/E.java", "package p; public class E {}"),
];

const UTIL: (&str, &str) = (
    "s/Util.java",
    "package s; public class Util {\n\
     public static final int ONE = 1;\n\
     public static int twice(int n) { return n * 2; }\n\
     public static int half(int n) { return n / 2; }\n}\n",
);

/// Asserts that `after`, in place of the main file, analyzes without errors.
fn assert_clean(after: &str, others: &[(&str, &str)]) {
    assert_eq!(Workspace::new(after, others).errors(), [], "{after}");
}

/// A name with one candidate gains its import, at its sorted place; a name
/// with two gains none; an organized block offers nothing.
#[test]
fn organize_adds_only_unambiguous_missing_imports() {
    let others = [
        ("p/A.java", "package p; public class A {}"),
        ("p/Twin.java", "package p; public class Twin {}"),
        ("q/Twin.java", "package q; public class Twin {}"),
        ("p/Z.java", "package p; public class Z {}"),
    ];
    let main = "package m;\n\nimport p.Z;\n\nclass Main { Z z; A a; Twin t; }\n";
    let workspace = Workspace::new(main, &others);
    let after = workspace.organized(ImportLayout::default()).unwrap();
    assert_eq!(
        after,
        "package m;\n\nimport p.A;\nimport p.Z;\n\nclass Main { Z z; A a; Twin t; }\n"
    );
    assert_eq!(
        Workspace::new(&after, &others).organized(ImportLayout::default()),
        None
    );
}

/// The first import of a file with none.
#[test]
fn organize_adds_the_first_import_of_a_file() {
    let main = "package m;\n\nclass Main { A a; }\n";
    let after = Workspace::new(main, &FIVE)
        .organized(ImportLayout::default())
        .unwrap();
    assert_eq!(after, "package m;\n\nimport p.A;\n\nclass Main { A a; }\n");
    assert_clean(&after, &FIVE);
}

/// An import that shadows an on-demand type stays, with or without a
/// threshold.
#[test]
fn organize_keeps_a_shadowing_import() {
    let others = [
        ("p/List.java", "package p; public class List {}"),
        ("q/List.java", "package q; public class List {}"),
        ("q/Other.java", "package q; public class Other {}"),
    ];
    let main = "package m;\n\nimport p.List;\nimport q.*;\n\nclass Main { List l; Other o; }\n";
    let workspace = Workspace::new(main, &others);
    assert_eq!(workspace.organized(ImportLayout::default()), None);
    assert_eq!(workspace.organized(thresholds(1, 1)), None);
}

/// Five imports of one package collapse at a threshold of five and not at
/// six, and organizing the result again offers nothing.
#[test]
fn imports_collapse_at_the_threshold() {
    let main = "package m;\n\nimport p.A;\nimport p.B;\nimport p.C;\nimport p.D;\nimport p.E;\n\n\
                class Main { A a; B b; C c; D d; E e; }\n";
    let workspace = Workspace::new(main, &FIVE);
    assert_eq!(workspace.organized(thresholds(6, 6)), None);
    let after = workspace.organized(thresholds(5, 5)).unwrap();
    assert_eq!(
        after,
        "package m;\n\nimport p.*;\n\nclass Main { A a; B b; C c; D d; E e; }\n"
    );
    assert_clean(&after, &FIVE);
    assert_eq!(
        Workspace::new(&after, &FIVE).organized(thresholds(5, 5)),
        None
    );
}

/// A collapse that would make a name ambiguous is not made. Once the
/// on-demand import that competes is spelled out, the single import shadows
/// the name and the collapse is safe, in one run.
#[test]
fn a_collapse_that_makes_a_name_ambiguous_is_refused() {
    let others = [
        ("p/A.java", "package p; public class A {}"),
        ("p/B.java", "package p; public class B {}"),
        ("p/X.java", "package p; public class X {}"),
        ("q/X.java", "package q; public class X {}"),
        ("q/Y.java", "package q; public class Y {}"),
    ];
    let main = "package m;\n\nimport p.A;\nimport p.B;\nimport q.*;\n\n\
                class Main { A a; B b; X x; Y y; }\n";
    let workspace = Workspace::new(main, &others);
    assert_eq!(workspace.errors(), []);
    assert_eq!(workspace.organized(thresholds(2, 2)), None);

    let one = main.replace(" Y y;", "");
    let after = Workspace::new(&one, &others)
        .organized(thresholds(2, 2))
        .unwrap();
    assert_eq!(
        after,
        "package m;\n\nimport p.*;\nimport q.X;\n\nclass Main { A a; B b; X x; }\n"
    );
    assert_clean(&after, &others);
    assert_eq!(
        Workspace::new(&after, &others).organized(thresholds(2, 2)),
        None
    );
}

/// An on-demand import that supplies fewer names than the threshold expands,
/// one that supplies none goes, and one whose package doesn't exist stays.
#[test]
fn an_on_demand_import_below_the_threshold_expands() {
    let main = "package m;\n\nimport p.*;\n\nclass Main { B b; A a; }\n";
    let after = Workspace::new(main, &FIVE)
        .organized(thresholds(3, 3))
        .unwrap();
    assert_eq!(
        after,
        "package m;\n\nimport p.A;\nimport p.B;\n\nclass Main { B b; A a; }\n"
    );
    assert_clean(&after, &FIVE);
    assert_eq!(
        Workspace::new(main, &FIVE).organized(thresholds(2, 2)),
        None
    );

    let unknown = "package m;\n\nimport gone.*;\n\nclass Main {}\n";
    assert_eq!(
        Workspace::new(unknown, &FIVE).organized(thresholds(3, 3)),
        None
    );
}

/// A name left unresolved leaves the thresholds alone, because the import
/// that supplies it may be one the analysis can't read.
#[test]
fn an_unresolved_name_stops_the_thresholds() {
    let main = "package m;\n\nimport p.*;\n\nclass Main { A a; Nowhere n; }\n";
    assert_eq!(
        Workspace::new(main, &FIVE).organized(thresholds(3, 3)),
        None
    );
}

/// Static imports collapse and expand by their own threshold.
#[test]
fn static_imports_follow_their_threshold() {
    let main = "package m;\n\nimport static s.Util.half;\nimport static s.Util.twice;\n\n\
                class Main { int f() { return twice(half(4)); } }\n";
    let workspace = Workspace::new(main, &[UTIL]);
    assert_eq!(workspace.organized(thresholds(2, 3)), None);
    let collapsed = workspace.organized(thresholds(9, 2)).unwrap();
    assert_eq!(
        collapsed,
        "package m;\n\nimport static s.Util.*;\n\n\
         class Main { int f() { return twice(half(4)); } }\n"
    );
    assert_clean(&collapsed, &[UTIL]);
    let expanded = Workspace::new(&collapsed, &[UTIL])
        .organized(thresholds(9, 3))
        .unwrap();
    assert_eq!(expanded, main);
}

#[test]
fn expand_on_demand_import_lists_what_the_file_uses() {
    let title = "Replace 'p.*' with single imports";
    let main = "package m;\n\nimport p.*;\n\n/** See {@link C}. */\nclass Main { B b; }\n";
    let after = Workspace::new(main, &FIVE).rewritten("p.*", title).unwrap();
    assert_eq!(
        after,
        "package m;\n\nimport p.B;\nimport p.C;\n\n/** See {@link C}. */\nclass Main { B b; }\n"
    );
    assert_clean(&after, &FIVE);

    let unused = "package m;\n\nimport p.*;\n\nclass Main {}\n";
    let after = Workspace::new(unused, &FIVE)
        .rewritten("p.*", "Remove unused import 'p.*'")
        .unwrap();
    assert_eq!(after, "package m;\n\nclass Main {}\n");

    let statics = "package m;\n\nimport static s.Util.*;\n\n\
                   class Main { int f() { return twice(ONE); } }\n";
    let after = Workspace::new(statics, &[UTIL])
        .rewritten("s.Util", "Replace 's.Util.*' with single imports")
        .unwrap();
    assert_eq!(
        after,
        "package m;\n\nimport static s.Util.ONE;\nimport static s.Util.twice;\n\n\
         class Main { int f() { return twice(ONE); } }\n"
    );
    assert_clean(&after, &[UTIL]);
}

/// From the import or from a use, every use is qualified, the type imported
/// and the static import removed.
#[test]
fn expand_static_import_qualifies_the_uses() {
    let main = "package m;\n\nimport static s.Util.twice;\n\n\
                class Main { int f() { return twice(twice(1)); } }\n";
    let expected = "package m;\n\nimport s.Util;\n\n\
                    class Main { int f() { return Util.twice(Util.twice(1)); } }\n";
    let workspace = Workspace::new(main, &[UTIL]);
    for (needle, title) in [
        ("s.Util", "Qualify the uses of 's.Util.twice'"),
        ("twice(1)", "Qualify the uses of 'twice'"),
    ] {
        assert_eq!(
            workspace.rewritten(needle, title).as_deref(),
            Some(expected)
        );
    }
    assert_clean(expected, &[UTIL]);
}

/// An on-demand static import stays while another of its names is used, and
/// a local of the type's name makes the qualifier the full name.
#[test]
fn expand_static_import_keeps_what_is_still_needed() {
    let main = "package m;\n\nimport static s.Util.*;\n\n\
                class Main { int f(int Util) { return twice(ONE) + Util; } }\n";
    let workspace = Workspace::new(main, &[UTIL]);
    let after = workspace
        .rewritten("twice(", "Qualify the uses of 'twice'")
        .unwrap();
    assert_eq!(
        after,
        "package m;\n\nimport static s.Util.*;\n\n\
         class Main { int f(int Util) { return s.Util.twice(ONE) + Util; } }\n"
    );
    assert_clean(&after, &[UTIL]);
}

/// A `case` label of an enum constant stays bare and needs no import.
#[test]
fn expand_static_import_leaves_enum_case_labels() {
    let color = ("s/Color.java", "package s; public enum Color { RED, BLUE }");
    let main = "package m;\n\nimport s.Color;\nimport static s.Color.RED;\n\n\
                class Main { boolean f(Color c) { switch (c) { case RED: return true; \
                default: return c == RED; } } }\n";
    let after = Workspace::new(main, &[color])
        .rewritten("s.Color.RED", "Qualify the uses of 's.Color.RED'")
        .unwrap();
    assert_eq!(
        after,
        "package m;\n\nimport s.Color;\n\n\
         class Main { boolean f(Color c) { switch (c) { case RED: return true; \
         default: return c == Color.RED; } } }\n"
    );
    assert_clean(&after, &[color]);
}

/// Missing imports count toward the threshold in the run that adds them, so
/// a second run offers nothing.
#[test]
fn added_imports_count_toward_the_threshold() {
    let main = "package m;\n\nclass Main { A a; B b; C c; D d; E e; }\n";
    let after = Workspace::new(main, &FIVE)
        .organized(thresholds(5, 5))
        .unwrap();
    assert_eq!(
        after,
        "package m;\n\nimport p.*;\n\nclass Main { A a; B b; C c; D d; E e; }\n"
    );
    assert_clean(&after, &FIVE);
    assert_eq!(
        Workspace::new(&after, &FIVE).organized(thresholds(5, 5)),
        None
    );
}

/// A static import that a call with a not yet imported argument type uses is
/// neither lost nor changed by a later run.
#[test]
fn a_static_wildcard_survives_a_missing_argument_type() {
    let others = [
        ("p/A.java", "package p; public class A {}"),
        (
            "s/Take.java",
            "package s; public class Take { public static void take(p.A a) {} }",
        ),
    ];
    let main = "package m;\n\nimport static s.Take.*;\n\n\
                class Main { void f(A a) { take(a); } }\n";
    let after = Workspace::new(main, &others)
        .organized(thresholds(5, 2))
        .unwrap();
    assert_eq!(
        after,
        "package m;\n\nimport p.A;\n\nimport static s.Take.take;\n\n\
         class Main { void f(A a) { take(a); } }\n"
    );
    assert_clean(&after, &others);
    assert_eq!(
        Workspace::new(&after, &others).organized(thresholds(5, 2)),
        None
    );
}

/// Once imports are added by another action, a configured threshold still
/// collapses them, once.
#[test]
fn organizing_after_single_imports_collapses_once() {
    let main = "package m;\n\nimport p.A;\nimport p.B;\n\nclass Main { A a; B b; }\n";
    assert_eq!(
        Workspace::new(main, &FIVE).organized(ImportLayout::default()),
        None
    );
    let after = Workspace::new(main, &FIVE)
        .organized(thresholds(2, 2))
        .unwrap();
    assert_eq!(
        Workspace::new(&after, &FIVE).organized(thresholds(2, 2)),
        None
    );
}

/// A package annotation is a use of its import.
#[test]
fn a_package_annotation_keeps_its_import() {
    let main = "@Marker\npackage m;\n\nimport p.*;\n";
    let expected = "@Marker\npackage m;\n\nimport p.Marker;\n";
    let path = "m/package-info.java";
    let workspace = Workspace::at(path, main, &[MARKER]);
    assert_eq!(workspace.errors(), []);
    assert_eq!(
        workspace
            .rewritten("p.*", "Replace 'p.*' with single imports")
            .as_deref(),
        Some(expected)
    );
    assert_eq!(
        workspace.organized(thresholds(2, 2)).as_deref(),
        Some(expected)
    );
    assert_eq!(
        Workspace::at(path, expected, &[MARKER]).errors(),
        [],
        "{expected}"
    );
    assert_eq!(
        Workspace::at(path, expected, &[MARKER])
            .organized(thresholds(1, 1))
            .as_deref(),
        Some(main)
    );
}

/// A single import that shadows a `java.lang` type stops the collapse that
/// would make the name ambiguous.
#[test]
fn a_java_lang_shadowing_import_stops_the_collapse() {
    let others = [
        (
            "java/lang/Integer.java",
            "package java.lang; public class Integer {}",
        ),
        ("p/Integer.java", "package p; public class Integer {}"),
        ("p/A.java", "package p; public class A {}"),
    ];
    let main = "package m;\n\nimport p.A;\nimport p.Integer;\n\n\
                class Main { A a; Integer i; }\n";
    assert_eq!(
        Workspace::new(main, &others).organized(thresholds(2, 2)),
        None
    );
}

/// Documentation links read names with Java's identifier rules.
#[test]
fn a_documentation_link_reads_java_identifiers() {
    let others = [("p/A\u{20ac}.java", "package p; public class A\u{20ac} {}")];
    let main = "package m;\n\nimport p.*;\n\n/** {@link A\u{20ac}} */\nclass Main {}\n";
    let after = Workspace::new(main, &others)
        .rewritten("p.*", "Replace 'p.*' with single imports")
        .unwrap();
    assert!(after.contains("import p.A\u{20ac};"), "{after}");
}

/// The full name is used only where it reads as the type: a local named as
/// its first segment refuses the rewrite.
#[test]
fn expand_static_import_refuses_a_shadowed_full_name() {
    let title = "Qualify the uses of 'twice'";
    let main = "package m;\n\nimport static s.Util.twice;\n\n\
                class Main { int f(int Util, int s) { return twice(1); } }\n";
    assert_eq!(
        Workspace::new(main, &[UTIL]).rewritten("twice(", title),
        None
    );
}

/// A type parameter in scope takes the first segment of the full name, also
/// where it is annotated or out of a static member's reach, and one of
/// another method takes nothing.
#[test]
fn expand_static_import_sees_type_parameters() {
    let title = "Qualify the uses of 'twice'";
    let main = |class: &str| format!("package m;\n\nimport static s.Util.twice;\n\n{class}\n");
    for class in [
        "class Main<s> { int f(int Util) { return twice(1); } }",
        "class Main<@Deprecated s> { int f(int Util) { return twice(1); } }",
        "class Main<s> { static int f(int Util) { return twice(1); } }",
        "class Main<s> { static class N { int f(int Util) { return twice(1); } } }",
        "class Main { <s> int f(int Util) { return twice(1); } }",
    ] {
        let after = Workspace::new(&main(class), &[UTIL]).rewritten("twice(", title);
        assert_eq!(after, None, "{class}");
    }
    for (class, call) in [
        (
            "class Main { <s> void g() {} int f(int Util) { return twice(1); } }",
            "return s.Util.twice(1);",
        ),
        (
            "class Main<Util> { int f() { return twice(1); } }",
            "return s.Util.twice(1);",
        ),
        (
            "class Main { int f() { class Util {} return twice(1); } }",
            "return s.Util.twice(1);",
        ),
    ] {
        let after = Workspace::new(&main(class), &[UTIL])
            .rewritten("twice(", title)
            .unwrap();
        assert!(after.contains(call), "{after}");
        assert_clean(&after, &[UTIL]);
    }
}

/// An inherited field named as the type takes the simple name.
#[test]
fn expand_static_import_sees_inherited_fields() {
    let base = ("m/Base.java", "package m; public class Base { int Util; }");
    let main = "package m;\n\nimport static s.Util.twice;\n\n\
                class Main extends Base { int f() { return twice(1); } }\n";
    let after = Workspace::new(main, &[UTIL, base])
        .rewritten("twice(", "Qualify the uses of 'twice'")
        .unwrap();
    assert!(after.contains("return s.Util.twice(1);"), "{after}");
    assert_clean(&after, &[UTIL, base]);
}

/// A constant of an enum that labels a switch on `int` is no enum label: it
/// is qualified like any use before its import goes.
#[test]
fn expand_static_import_qualifies_an_int_case_label() {
    let color = (
        "s/Color.java",
        "package s; public enum Color { RED; public static final int N = 1; }",
    );
    let main = "package m;\n\nimport static s.Color.N;\n\n\
                class Main { int f(int x) { switch (x) { case N: return N; default: return 0; } } }\n";
    let after = Workspace::new(main, &[color])
        .rewritten("s.Color.N", "Qualify the uses of 's.Color.N'")
        .unwrap();
    assert_eq!(
        after,
        "package m;\n\nimport s.Color;\n\n\
         class Main { int f(int x) { switch (x) { case Color.N: return Color.N; default: return 0; } } }\n"
    );
    assert_clean(&after, &[color]);
}
