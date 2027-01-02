// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The item tree of a diet parse equals the item tree of a full parse, on
//! valid files and on files with syntax errors (REQ-3002).
//!
//! The properties run from a fixed seed, so a run fails for a change and not
//! for its luck. Search for a file whose trees still differ with other seeds and
//! more cases: `PROPTEST_RNG_SEED=7 PROPTEST_CASES=5000`. Add what that finds to
//! `regressions.rs`.

mod generate;
mod java;
mod kotlin;
mod regressions;

use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::test_runner::{RngSeed, TestRunner};
use vlie_core::{FileId, Language};
use vlie_item_tree::{
    ClassItem, ClassKind, DeclarationNodeTable, FileAstId, Item, ItemTree, MemberItem, Modifiers,
    Name, PropertyItem, extract_item_tree,
};
use vlie_parse_queries::queries::parse_text;
use vlie_parse_queries::{ParseMode, SyntaxNode, identifier_name};
use vlie_syntax_kind::SyntaxKind;

/// The default configuration from a fixed seed, unless the environment sets one.
fn config() -> ProptestConfig {
    let mut config = ProptestConfig::default();
    if config.rng_seed == RngSeed::Random {
        config.rng_seed = RngSeed::Fixed(1);
    }
    config
}

/// How many of 200 sources from `sources` the full parser finds no error in.
fn count_valid(path: &str, language: Language, sources: impl Strategy<Value = String>) -> usize {
    let mut runner = TestRunner::new(config());
    (0..200)
        .filter(|_| {
            let source = sources.new_tree(&mut runner).expect("a source").current();
            parse_text(path, &source, language, ParseMode::Full)
                .errors
                .is_empty()
        })
        .count()
}

/// The properties need both files that parse and files that don't.
#[test]
fn generators_compose_many_valid_files_and_damage_most() {
    use generate::Lexer;
    let java = "/src/C.java";
    assert!(count_valid(java, Language::Java, java::UNIT.sources()) > 120);
    let damaged = java::UNIT.damaged(Lexer::Java, java::STRAYS);
    assert!(count_valid(java, Language::Java, damaged) < 50);
    let kotlin = "/src/a.kt";
    assert!(count_valid(kotlin, Language::Kotlin, kotlin::FILE.sources()) > 80);
    let damaged = kotlin::FILE.damaged(Lexer::Kotlin, kotlin::STRAYS);
    assert!(count_valid(kotlin, Language::Kotlin, damaged) < 50);
}

/// Parse `source` as the file `path` in both modes and require equal item
/// trees whose ids name the same declarations in both syntax trees.
fn check_parity(path: &str, source: &str, language: Language) -> Result<ItemTree, TestCaseError> {
    let [diet, full] = [ParseMode::Diet, ParseMode::Full]
        .map(|mode| parse_text(path, source, language, mode).cst());
    let [diet_tree, full_tree] =
        [&diet, &full].map(|root| extract_item_tree(FileId::new(0), root, language));
    prop_assert_eq!(
        &diet_tree,
        &full_tree,
        "diet and full item trees of\n{}",
        source
    );

    let [diet_nodes, full_nodes] =
        [&diet, &full].map(|root| DeclarationNodeTable::new(root, language));
    for (id, expected) in declared(&full_tree) {
        let [in_diet, in_full] = [&diet_nodes, &full_nodes].map(|nodes| nodes.get(id));
        let (Some(in_diet), Some(in_full)) = (in_diet, in_full) else {
            return Err(TestCaseError::fail(format!(
                "no node for {id:?} of\n{source}"
            )));
        };
        prop_assert_eq!(
            (in_diet.kind(), in_diet.text_range()),
            (in_full.kind(), in_full.text_range()),
            "the node of {:?} of\n{}",
            id,
            source
        );
        prop_assert!(
            expected.is_declared_by(in_full),
            "{:?} names {:?}, not {:?}, in\n{}",
            id,
            in_full,
            expected,
            source
        );
    }
    Ok(full_tree)
}

/// Require parity of a hand-written file, and return its item tree.
#[track_caller]
fn assert_parity(path: &str, source: &str, language: Language) -> ItemTree {
    match check_parity(path, source, language) {
        Ok(tree) => tree,
        Err(error) => panic!("{error}"),
    }
}

/// The declaration an id has to name: the kinds its node can have, and the name
/// written there. A missing name and a synthesized member's are written nowhere.
#[derive(Debug)]
struct Declared<'a> {
    kinds: &'static [SyntaxKind],
    name: &'a str,
}

const CLASSES: &[SyntaxKind] = &[
    SyntaxKind::CLASS_DECL,
    SyntaxKind::INTERFACE_DECL,
    SyntaxKind::ENUM_DECL,
    SyntaxKind::RECORD_DECL,
    SyntaxKind::ANNOTATION_DECL,
    SyntaxKind::KT_CLASS_DECL,
    SyntaxKind::KT_OBJECT_DECL,
];
const FUNCTIONS: &[SyntaxKind] = &[
    SyntaxKind::METHOD_DECL,
    SyntaxKind::ANNOTATION_ELEM,
    SyntaxKind::KT_FUN_DECL,
];
const FIELDS: &[SyntaxKind] = &[SyntaxKind::FIELD_DECL];
const PROPERTIES: &[SyntaxKind] = &[SyntaxKind::KT_PROPERTY_DECL, SyntaxKind::KT_CLASS_PARAM];
const GETTERS: &[SyntaxKind] = &[SyntaxKind::KT_GETTER];
const SETTERS: &[SyntaxKind] = &[SyntaxKind::KT_SETTER];
const CONSTRUCTORS: &[SyntaxKind] = &[
    SyntaxKind::CONSTRUCTOR_DECL,
    SyntaxKind::KT_PRIMARY_CONSTRUCTOR,
    SyntaxKind::KT_SECONDARY_CONSTRUCTOR,
];
const CONSTANTS: &[SyntaxKind] = &[SyntaxKind::ENUM_CONSTANT, SyntaxKind::KT_ENUM_ENTRY];
const INITIALIZERS: &[SyntaxKind] = &[SyntaxKind::INITIALIZER_BLOCK, SyntaxKind::KT_INIT_BLOCK];
const ALIASES: &[SyntaxKind] = &[SyntaxKind::KT_TYPEALIAS_DECL];
const MODULES: &[SyntaxKind] = &[SyntaxKind::MODULE_DECL];

impl Declared<'_> {
    fn is_declared_by(&self, node: &SyntaxNode) -> bool {
        self.kinds.contains(&node.kind())
            && (self.name.is_empty()
                || node
                    .descendants_with_tokens()
                    .filter_map(|part| part.into_token())
                    .any(|token| identifier_name(token.text()) == self.name))
    }
}

/// Each id of `tree` with the declaration it has to name.
fn declared(tree: &ItemTree) -> Vec<(FileAstId, Declared<'_>)> {
    let mut ids = Vec::new();
    for item in &tree.items {
        match item {
            Item::Class(class) => declared_by_class(class, &mut ids),
            Item::Function(f) => ids.push(entry(f.ast_id, FUNCTIONS, &f.name)),
            Item::Property(property) => declared_by_property(property, &mut ids),
            Item::TypeAlias(alias) => ids.push(entry(alias.ast_id, ALIASES, &alias.name)),
            Item::Module(module) => ids.push(nameless(module.ast_id, MODULES)),
        }
    }
    ids
}

fn entry<'a>(
    id: FileAstId,
    kinds: &'static [SyntaxKind],
    name: &'a Name,
) -> (FileAstId, Declared<'a>) {
    let name = name.as_str();
    (id, Declared { kinds, name })
}

fn nameless(id: FileAstId, kinds: &'static [SyntaxKind]) -> (FileAstId, Declared<'static>) {
    (id, Declared { kinds, name: "" })
}

fn declared_by_class<'a>(class: &'a ClassItem, ids: &mut Vec<(FileAstId, Declared<'a>)>) {
    match &class.name {
        // An unnamed companion is `Companion`.
        Some(name) if class.kind != ClassKind::CompanionObject => {
            ids.push(entry(class.ast_id, CLASSES, name));
        }
        _ => ids.push(nameless(class.ast_id, CLASSES)),
    }
    // A member the class implies has the id of the class.
    let implied = |id| id == class.ast_id;
    for member in &class.members {
        match member {
            MemberItem::Method(f) if implied(f.ast_id) => {}
            MemberItem::Field(field) if implied(field.ast_id) => {}
            MemberItem::Property(property) if implied(property.ast_id) => {}
            MemberItem::Constructor(c) if implied(c.ast_id) => {}
            member => declared_by_member(member, ids),
        }
    }
}

fn declared_by_member<'a>(member: &'a MemberItem, ids: &mut Vec<(FileAstId, Declared<'a>)>) {
    match member {
        // A data class's `componentN` has the id of the property it reads.
        MemberItem::Method(f) if f.modifiers.contains(Modifiers::SYNTHETIC) => {
            ids.push(nameless(f.ast_id, PROPERTIES));
        }
        MemberItem::Method(f) => ids.push(entry(f.ast_id, FUNCTIONS, &f.name)),
        MemberItem::Field(field) => ids.push(entry(field.ast_id, FIELDS, &field.name)),
        MemberItem::Property(property) => declared_by_property(property, ids),
        MemberItem::Constructor(c) => ids.push(nameless(c.ast_id, CONSTRUCTORS)),
        MemberItem::Initializer(block) => ids.push(nameless(block.ast_id, INITIALIZERS)),
        MemberItem::Nested(class) => declared_by_class(class, ids),
        MemberItem::TypeAlias(alias) => ids.push(entry(alias.ast_id, ALIASES, &alias.name)),
        MemberItem::EnumConstant(constant) => {
            ids.push(entry(constant.ast_id, CONSTANTS, &constant.name));
            for member in &constant.body_members {
                declared_by_member(member, ids);
            }
        }
    }
}

fn declared_by_property<'a>(property: &'a PropertyItem, ids: &mut Vec<(FileAstId, Declared<'a>)>) {
    ids.push(entry(property.ast_id, PROPERTIES, &property.name));
    for accessor in &property.accessors {
        let kinds = if accessor.setter { SETTERS } else { GETTERS };
        ids.push(nameless(accessor.ast_id, kinds));
    }
}
