// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_documentation::documentation::java::{JavaDocTarget, doc_reference_targets};
use vlie_core::Language;
use vlie_hir_queries::CstPtr;
use vlie_salsa::{SourceFile, TestDb};

/// What each reference of `file` names, by its text, in source order.
fn named(db: &TestDb, file: SourceFile) -> Vec<(String, &'static str)> {
    let content = file.content(db.db()).clone();
    let targets = doc_reference_targets(db.db(), file);
    let mut found: Vec<_> = targets.iter().collect();
    found.sort_by_key(|r| r.range.start());
    found
        .into_iter()
        .map(|r| {
            let what = match r.target {
                JavaDocTarget::Member { .. } => "member",
                JavaDocTarget::Type(_) => "type",
                JavaDocTarget::TypeVariable { .. } => "variable",
                JavaDocTarget::Local { .. } => "local",
                JavaDocTarget::Unresolved => "unresolved",
                JavaDocTarget::NotInScope => "not in scope",
                JavaDocTarget::Unknown => "unknown",
                _ => "other",
            };
            (content[r.range].to_owned(), what)
        })
        .collect()
}

#[test]
fn bounds_that_run_in_a_cycle_name_nothing() {
    let (mut db, file) = TestDb::single_java(
        "interface A {\n  /** {@link #g(T)} {@link T#f} {@link T} */\n  <T extends U, U extends T> void g(T t);\n}",
    );
    db.seal_workspace();
    assert_eq!(
        named(&db, file),
        [
            ("#g(T)".to_owned(), "member"),
            ("T#f".to_owned(), "unknown"),
            ("T".to_owned(), "variable"),
        ]
    );
}

/// A class path that isn't whole could hold a name nothing in scope has, and
#[test]
fn targets_follow_edits_of_declarations_imports_and_other_files() {
    let mut db = TestDb::new();
    let (other, _) = db.add_file_at(
        "p/B.java",
        "package p; public interface B { void f(int a); }",
        Language::Java,
    );
    let use_site = "import p.B;\ninterface A {\n  /** {@link B#f(int)} {@link #own} */\n  int X = 1;\n  void own();\n}";
    let (file, _) = db.add_file_at("A.java", use_site, Language::Java);
    db.seal_workspace();
    let spelled = |db: &TestDb| -> Vec<&'static str> {
        named(db, file).into_iter().map(|(_, what)| what).collect()
    };
    assert_eq!(spelled(&db), ["member", "member"]);

    db.set_file_text(
        other,
        "package p; public interface B { void f(long a, long b); }",
    );
    assert_eq!(spelled(&db), ["unresolved", "member"]);

    db.set_file_text(file, &use_site.replace("void own();", "void mine();"));
    assert_eq!(spelled(&db), ["unresolved", "unresolved"]);

    db.set_file_text(file, &use_site.replace("import p.B;", ""));
    assert_eq!(spelled(&db), ["not in scope", "member"]);
}

#[test]
fn a_comment_is_keyed_by_its_declaration() {
    let source = "interface A {\n  /// [#b]\n  int a = 1;\n  int b = 2;\n}";
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let field = root
        .descendants()
        .find(|n| n.kind() == vlie_syntax_kind::SyntaxKind::FIELD_DECL)
        .expect("a field");
    let targets = doc_reference_targets(db.db(), file);
    let of = targets.of(&CstPtr::from_node(&field, rowan::TextSize::default()));
    assert_eq!(of.len(), 1);
    assert_eq!(&source[of[0].range], "#b");
}

#[test]
fn java_doc_scope_keeps_exact_local_and_nested_member_owner_identities() {
    use vlie_analysis_documentation::documentation::java::JavaDocScope;
    use vlie_analysis_semantic_context::semantic::SemanticContext;
    use vlie_parse_queries::doc_comment::{DocItem, attached_comment};
    use vlie_syntax_kind::SyntaxKind;

    let source = concat!(
        "class Outer {\n",
        "    Object anon = new Object() {\n",
        "        static class SameName {\n",
        "            static final int K = 1;\n",
        "            /** {@link #K} */\n",
        "            int memberField;\n",
        "        }\n",
        "        void methodWithLocal() {\n",
        "            class SameName {\n",
        "                static int K = 2;\n",
        "                /** {@link #K} */\n",
        "                int localField;\n",
        "                class MemberOfLocal {\n",
        "                    static int OWN = 9;\n",
        "                    /** {@link #K} */\n",
        "                    int innerField;\n",
        "                    /** {@link #OWN} */\n",
        "                    int innerOwnField;\n",
        "                }\n",
        "            }\n",
        "        }\n",
        "    };\n",
        "}\n",
    );
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let cx = SemanticContext::new(db.db(), file);
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let resolve_owner = |marker: &str| {
        let offset = source.find(marker).expect(marker);
        let field = root
            .descendants()
            .filter(|n| {
                n.kind() == SyntaxKind::FIELD_DECL
                    && usize::from(n.text_range().start()) <= offset
                    && offset < usize::from(n.text_range().end())
            })
            .last()
            .expect("field decl");
        let doc = attached_comment(&field)
            .expect("comment")
            .parse()
            .expect("parsed");
        let reference = doc
            .items()
            .into_iter()
            .find_map(|item| match item {
                DocItem::Reference { reference, .. } => Some(reference),
                _ => None,
            })
            .expect("reference");
        match JavaDocScope::new(&cx, &field).resolve(reference) {
            JavaDocTarget::Local {
                owner: Some(tid),
                field: true,
                ..
            } => tid,
            other => panic!("expected Local target for {marker}, got {other:?}"),
        }
    };
    let member_same = resolve_owner("memberField");
    let local_same = resolve_owner("localField");
    let member_of_local_k = resolve_owner("innerField");
    let member_of_local_own = resolve_owner("innerOwnField");
    assert_ne!(
        member_same, local_same,
        "method-local SameName must not collide with anonymous member SameName"
    );
    assert_eq!(
        local_same, member_of_local_k,
        "MemberOfLocal resolves #K to its enclosing method-local SameName, not the anonymous member"
    );
    assert_ne!(
        member_of_local_own, local_same,
        "MemberOfLocal resolves #OWN to its own exact nested-in-local TypeId"
    );
    assert_ne!(member_of_local_own, member_same);
}
