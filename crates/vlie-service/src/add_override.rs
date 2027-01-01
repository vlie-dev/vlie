// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java method header rewrites for missing `@Override` (REQ-8772).

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_common::{JavaVersion, Language, SyntaxKind};
use vlie_def::{DeclKind, MemberItem, Modifiers, Visibility};
use vlie_hir::DefKind;
use vlie_parser::ast::java::{make, modifier_annotations};
use vlie_parser::{AstNode, SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, FqName, SourceFile, VlieDatabase, WellKnownAnnotation};

use crate::fixes::{ActionKind, FixData, FixProvider, LanguageLevel};
use crate::formatting::FormatOptions;
use crate::navigation;
use crate::refactor::types::scope::NameScope;
use crate::symbol::SymbolId;
use crate::transaction::{RefactoringTransaction, Splice, TransactionError};

pub(crate) struct AddOverride;

impl FixProvider for AddOverride {
    fn kind(&self) -> ActionKind {
        ActionKind::Rewrite
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn min_level(&self) -> Option<LanguageLevel> {
        Some(LanguageLevel::Java(JavaVersion(5)))
    }

    fn id(&self, _: &FixData) -> SmolStr {
        SmolStr::new_static("add-override")
    }

    fn offer_range(
        &self,
        db: &VlieDatabase,
        file: SourceFile,
        range: TextRange,
    ) -> Vec<(String, FixData)> {
        let Some(method) = at_header(db, file, range) else {
            return Vec::new();
        };
        vec![(
            "Add '@Override'".to_owned(),
            FixData::AddOverride { method },
        )]
    }

    fn compute(
        &self,
        _registry: &[&dyn FixProvider],
        db: &VlieDatabase,
        file: SourceFile,
        data: &FixData,
        options: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let FixData::AddOverride { method } = data else {
            return None;
        };
        Some(insert(db, file, method, options))
    }
}

fn at_header(db: &dyn Db, file: SourceFile, range: TextRange) -> Option<SymbolId> {
    let parse = vlie_parser::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    if !root.text_range().contains_range(range) {
        return None;
    }
    let method = vlie_parser::positioning::token_at_offset(&root, range.start())
        .right_biased()?
        .parent_ancestors()
        .find(|node| node.kind() == SyntaxKind::METHOD_DECL)?;
    let header = header(&method)?;
    if !header.contains(range.start()) || !header.contains_range(range) {
        return None;
    }
    eligible(db, file, &method)
}

fn header(method: &SyntaxNode) -> Option<TextRange> {
    let start = method
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|token| !token.kind().is_trivia())?
        .text_range()
        .start();
    let end = method
        .children()
        .find(|n| n.kind() == SyntaxKind::PARAM_LIST)?
        .text_range()
        .end();
    Some(TextRange::new(start, end))
}

/// Match the declared method by its name range, so overloads and nested types stay distinct.
fn eligible(db: &dyn Db, file: SourceFile, method: &SyntaxNode) -> Option<SymbolId> {
    if file.language(db) != Language::Java || method.kind() != SyntaxKind::METHOD_DECL {
        return None;
    }
    let class = method.parent()?.parent()?;
    if !matches!(
        class.kind(),
        SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
    ) {
        return None;
    }
    let token = navigation::header_name(method)?;
    // No action where neither spelling of the annotation resolves.
    spelling(db, file, &token)?;
    let owner = navigation::source_type(db, file, &class)?;
    let tree = vlie_def::queries::item_tree(db, file);
    let item = vlie_def::class_item_for_fqn(tree, &owner.fqn(db))?;
    let names = vlie_hir::decl_name_ranges(db, file);
    let index = item.members.iter().position(|m| {
        matches!(m, MemberItem::Method(f)
        if names.get(f.ast_id.0 as usize) == Some(&token.text_range()))
    })?;
    let MemberItem::Method(function) = &item.members[index] else {
        return None;
    };
    if function.modifiers.contains(Modifiers::STATIC)
        || function.visibility == Visibility::Private
        || (function.params.is_empty()
            && item
                .record_components
                .iter()
                .any(|c| c.name == function.name))
    {
        return None;
    }
    let enclosing = navigation::enclosing_class_path(&token);
    for annotation in modifier_annotations(method) {
        let segments = navigation::annotation_name(annotation.syntax());
        if segments
            .last()
            .is_some_and(|name| name.text() == "Override")
            && navigation::resolve_segments(db, file, &segments, &enclosing)
                .is_none_or(|ty| ty.fqn(db).is_annotation(WellKnownAnnotation::Override))
        {
            return None;
        }
    }
    let index = u32::try_from(index).ok()?;
    let overrides = vlie_infer::overridden_methods(db, file.file_id(db), owner)?;
    let overridden = overrides.get(&index)?;
    if overridden.is_empty() {
        return None;
    }
    // Java 5 permits @Override only for superclass methods. Java 6 also
    // permits it for interface implementations. A superclass match suffices.
    if vlie_salsa::resolve_target_versions(db, file.file_id(db)).java < JavaVersion(6)
        && overridden.iter().all(|(owner, _)| {
            let kind = vlie_def::type_decl_from(db, file.file_id(db), *owner).kind(db);
            kind.is_interface_like() || kind == DeclKind::AnnotationDecl
        })
    {
        return None;
    }
    SymbolId::of(
        db,
        &DefKind::Function(vlie_hir::MemberId::new(owner, index)),
    )
}

/// The name that means `java.lang.Override` at the method `name` declares.
fn spelling(db: &dyn Db, file: SourceFile, name: &SyntaxToken) -> Option<SmolStr> {
    let names = NameScope::new(db, file, name.text_range().start());
    names.spelling(&FqName::from_segments("java.lang", &["Override"]))
}

fn current_method(db: &dyn Db, file: SourceFile, method: &SymbolId) -> Option<SyntaxNode> {
    let symbol = method.resolve(db)?;
    let location = navigation::def_location(db, &symbol)?;
    if !vlie_salsa::same_declaring_file(db, location.file, file.file_id(db)) {
        return None;
    }
    let node = navigation::declaration_node(db, location.file, location.ast_id)?;
    (eligible(db, file, &node)?.eq(method)).then_some(node)
}

fn insert(
    db: &dyn Db,
    file: SourceFile,
    method: &SymbolId,
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    let id = file.file_id(db);
    let stale = || TransactionError::StaleContent(id);
    let declared = current_method(db, file, method).ok_or_else(stale)?;
    // A splice edits the written tree, not the expanded one declarations are
    // located in.
    let parse = vlie_parser::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let span = (declared.text_range(), declared.kind());
    let node = navigation::declaration_node_at(&root, span).ok_or_else(stale)?;
    let name = navigation::header_name(&node).ok_or_else(stale)?;
    let spelled = spelling(db, file, &name).ok_or_else(stale)?;
    let release = vlie_salsa::resolve_target_versions(db, id).java;
    let segments: Vec<&str> = spelled.split('.').collect();
    let segments = segments
        .iter()
        .map(|segment| make::Identifier::new(segment, release, make::NameContext::Ordinary))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| stale())?;
    let (first, rest) = segments.split_first().ok_or_else(stale)?;
    let annotation = make::annotation(first, rest, None);
    let modifiers = node
        .children()
        .find(|child| child.kind() == SyntaxKind::MODIFIER_LIST)
        .ok_or_else(stale)?;
    let first_modifier = modifiers
        .children_with_tokens()
        .find(|element| !element.kind().is_trivia());
    let splice = match first_modifier {
        Some(anchor) => Splice::InsertBefore(anchor, annotation.syntax().clone()),
        None => {
            let list = make::modifier_list(&[make::Modifier::Annotation(&annotation)]);
            Splice::Replace(modifiers, list.syntax().clone())
        }
    };
    let mut tx = RefactoringTransaction::new("Add '@Override'");
    // An annotation the formatter can't place is still valid where it is.
    let _ = tx.splice(db, id, &[splice], options)?;
    tx.validate(db)
}

#[cfg(test)]
mod tests {
    use rowan::{TextRange, TextSize};
    use vlie_salsa::TestDb;

    use crate::fixes::{ActionKind, code_actions, compute_fix};
    use crate::formatting::FormatOptions;
    use vlie_formatter::imports::ImportLayout;

    fn rewrite(text: &str, at: &str) -> Option<String> {
        let mut db = TestDb::new();
        db.add_java(
            "package java.lang; public class Object { public String toString(){return null;} }",
        );
        let file = db.add_java(text).0;
        db.seal_workspace();
        let offset = TextSize::of(&text[..text.rfind(at).unwrap()]);
        let actions: Vec<_> = code_actions(
            db.db(),
            file,
            Some(TextRange::empty(offset)),
            &[],
            &[],
            &|kind| kind == ActionKind::Rewrite,
            &ImportLayout::default,
        )
        .into_iter()
        .filter(|action| action.id == "add-override")
        .collect();
        let action = actions.first()?;
        assert_eq!(actions.len(), 1);
        assert_eq!(action.title, "Add '@Override'");
        assert_eq!(action.diagnostic, None);
        let tx = compute_fix(db.db(), file, &action.data, &FormatOptions::default()).unwrap();
        Some(crate::transaction::apply(text, &tx.file_edits[0].edits))
    }

    #[test]
    fn override_language_level_gates_offer_and_stale_resolve() {
        for (text, method, minimum) in [
            (
                "class B { void run() {} } class C extends B { void run() {} }",
                "run",
                5,
            ),
            (
                "interface I { void run(); } class C implements I { public void run() {} }",
                "run",
                6,
            ),
            (
                "@interface A { String value(); } abstract class C implements A { public String value() { return null; } }",
                "value",
                6,
            ),
        ] {
            let (mut db, file) = TestDb::single_java(text);
            db.seal_workspace();
            let id = file.file_id(db.db());
            let offset = TextSize::of(&text[..text.rfind(method).unwrap()]);
            let mut cached = None;
            for release in [6, 5, 4] {
                let versions = vlie_salsa::LanguageVersions::new(
                    db.db(),
                    [(
                        id,
                        vlie_common::TargetVersions {
                            java: vlie_common::JavaVersion(release),
                            ..Default::default()
                        },
                    )]
                    .into_iter()
                    .collect(),
                    Default::default(),
                );
                db.db_mut().set_language_versions(versions);
                let actions: Vec<_> = code_actions(
                    db.db(),
                    file,
                    Some(TextRange::empty(offset)),
                    &[],
                    &[],
                    &|kind| kind == ActionKind::Rewrite,
                    &ImportLayout::default,
                )
                .into_iter()
                .filter(|action| action.id == "add-override")
                .collect();
                assert_eq!(
                    actions.len(),
                    usize::from(release >= minimum),
                    "{text}, Java {release}"
                );
                if let Some(action) = actions.first() {
                    cached = Some(action.data.clone());
                }
                let result = compute_fix(
                    db.db(),
                    file,
                    cached.as_ref().unwrap(),
                    &FormatOptions::default(),
                );
                assert_eq!(result.is_ok(), release >= minimum, "{text}, Java {release}");
                if release < minimum {
                    assert!(matches!(
                        result,
                        Err(crate::transaction::TransactionError::StaleContent(_))
                    ));
                }
            }
        }
    }

    #[test]
    fn override_requires_the_entire_selection_to_be_in_the_header() {
        let text = "interface I { void run(); } class A implements I { public void run() {} }";
        let (mut db, file) = TestDb::single_java(text);
        db.seal_workspace();
        let start = TextSize::of(&text[..text.find("public").unwrap()]);
        for (selection, expected) in [("public void run()", 1), ("public void run() {", 0)] {
            let range = TextRange::at(start, TextSize::of(selection));
            let actions: Vec<_> = code_actions(
                db.db(),
                file,
                Some(range),
                &[],
                &[],
                &|_| true,
                &ImportLayout::default,
            )
            .into_iter()
            .filter(|action| action.id == "add-override")
            .collect();
            assert_eq!(actions.len(), expected, "{selection}");
        }
    }

    #[test]
    fn override_preserves_docs_annotations_indent_and_line_endings() {
        let text = "class B { void run(int n) {} }\r\nclass C extends B {\r\n\t/** Doc. */\r\n\t@Deprecated public void run(int n) {}\r\n}";
        for at in ["@Deprecated", "public", "void", "run", "int n"] {
            assert_eq!(
                rewrite(text, at),
                Some(text.replace("@Deprecated", "@Override\r\n\t@Deprecated")),
                "{at}"
            );
        }
    }

    #[test]
    fn override_uses_the_matching_supertype_signature() {
        for text in [
            "interface I { void run(); } class A implements I { public void run() {} }",
            "interface I { void run(); } interface J extends I { public void run(); }",
            "class A { public String toString() { return null; } }",
            "class B { void run() {} } class A extends B { void run(int x) {} public void run() {} }",
        ] {
            assert_eq!(
                rewrite(text, "public"),
                Some(text.replace("public", "@Override\npublic")),
                "{text}"
            );
        }
    }

    #[test]
    fn override_skips_ineligible_methods_and_bodies() {
        for (declaration, at) in [
            ("@Override void run() {}", "run"),
            ("@java.lang.Override void run() {}", "run"),
            ("static void run() {}", "run"),
            ("private void run() {}", "run"),
            ("void other() {}", "other"),
            ("void run(int x) {}", "run"),
            ("void run() { return; }", "return"),
            ("C() {}", "C()"),
            (
                "void f() { class Local extends B { void run() {} } }",
                "run",
            ),
            ("B b = new B() { void run() {} };", "run"),
        ] {
            let text =
                format!("class B {{ void run() {{}} }} class C extends B {{ {declaration} }}");
            assert_eq!(rewrite(&text, at), None, "{declaration}");
        }
    }

    #[test]
    fn override_is_not_offered_when_no_spelling_resolves() {
        let text = "interface I { void run(); } class C implements I { @interface Override {} class java {}\n    public void run() {} }";
        assert_eq!(rewrite(text, "run"), None);
    }

    #[test]
    fn override_qualifies_when_a_member_shadows_java_lang_override() {
        let text = "interface I { void run(); } class C implements I { @interface Override {}\n    @Override public void run() {} }";
        assert_eq!(
            rewrite(text, "run"),
            Some(text.replace("@Override", "@java.lang.Override\n    @Override"))
        );
    }
}
