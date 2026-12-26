// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The hash of each declaration of a file, and every name that other files
//! spell the declaration by.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use smol_str::{SmolStr, format_smolstr};
use vlie_common::{Language, SyntaxKind};
use vlie_def::jvm_names::{self, Container};
use vlie_def::{
    ClassItem, ClassKind, ConstructorItem, DeclarationNodeTable, FieldItem, FileAstId,
    FunctionItem, ImportItem, Item, ItemTree, MemberItem, Modifiers, Name, PropertyItem,
    TypeAliasItem, TypeRef,
};
use vlie_parser::SyntaxNode;
use xxhash_rust::xxh3::Xxh3;

use super::{DEPRECATED_MARKER, DeclarationHash, DeclarationPart, walk_declarations};
use crate::word_filter::{called_words, filter_word, spelled_name};

/// The name [`super::declaration_hashes`] gives what belongs to no
/// declaration, such as an import that only bodies use. No identifier can
/// spell it.
pub const FILE_SCOPE: &str = "<file>";

/// One declaration the source of a file writes.
pub(crate) struct Declared<'t> {
    /// The declaration node in the file's syntax tree.
    pub(crate) id: FileAstId,
    /// The simple name it is hashed under.
    pub(crate) name: Name,
    /// The type it is a member of.
    owner: Option<&'t ClassItem>,
    item: DeclaredItem<'t>,
}

/// What a [`Declared`] declares.
enum DeclaredItem<'t> {
    Type(&'t ClassItem),
    Function(&'t FunctionItem),
    Property(&'t PropertyItem),
    Field(&'t FieldItem),
    EnumConstant,
    Constructor(&'t ConstructorItem),
    Alias(&'t TypeAliasItem),
    Other,
}

/// The syntax that reaches a declaration without spelling its name.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ImplicitUse {
    /// A Kotlin operator or construct calls an `operator` function.
    KotlinOperator,
    /// A Java enhanced `for` calls `iterator()`.
    EnhancedFor,
    /// A Java try-with-resources statement calls `close()`.
    TryWithResources,
}

/// Every declaration of `tree` the source writes, in source order, a type
/// before its members. A member the language or an extension generates isn't
/// one.
pub(crate) fn declared(tree: &ItemTree) -> Vec<Declared<'_>> {
    let mut out = Vec::new();
    for item in &tree.items {
        let (id, name, item) = match item {
            Item::Class(class) => {
                declare_type(class, &mut out);
                continue;
            }
            Item::Function(f) => (f.ast_id, &f.name, DeclaredItem::Function(f)),
            Item::Property(p) => (p.ast_id, &p.name, DeclaredItem::Property(p)),
            Item::TypeAlias(alias) => (alias.ast_id, &alias.name, DeclaredItem::Alias(alias)),
            Item::Module(module) => (module.ast_id, &module.name, DeclaredItem::Other),
        };
        out.push(Declared {
            id,
            name: name.clone(),
            owner: None,
            item,
        });
    }
    out
}

/// Add the top-level type `class` to `out`, and all that is declared in it.
fn declare_type<'t>(class: &'t ClassItem, out: &mut Vec<Declared<'t>>) {
    enum Step<'t> {
        Type(&'t ClassItem, Option<&'t ClassItem>),
        Member(&'t ClassItem, &'t MemberItem),
    }
    let mut steps = vec![Step::Type(class, None)];
    while let Some(step) = steps.pop() {
        let (class, member) = match step {
            Step::Member(owner, MemberItem::Nested(nested)) => {
                steps.push(Step::Type(nested, Some(owner)));
                continue;
            }
            Step::Type(class, owner) => {
                out.push(Declared {
                    id: class.ast_id,
                    name: type_name(class),
                    owner,
                    item: DeclaredItem::Type(class),
                });
                let members = class.members.iter().rev();
                steps.extend(members.map(|member| Step::Member(class, member)));
                continue;
            }
            Step::Member(class, member) => (class, member),
        };
        let (id, name, item) = match member {
            MemberItem::Method(f) => (f.ast_id, f.name.clone(), DeclaredItem::Function(f)),
            MemberItem::Field(f) => (f.ast_id, f.name.clone(), DeclaredItem::Field(f)),
            MemberItem::Property(p) => (p.ast_id, p.name.clone(), DeclaredItem::Property(p)),
            MemberItem::EnumConstant(c) => (c.ast_id, c.name.clone(), DeclaredItem::EnumConstant),
            MemberItem::Constructor(c) => {
                (c.ast_id, type_name(class), DeclaredItem::Constructor(c))
            }
            MemberItem::TypeAlias(alias) => {
                (alias.ast_id, alias.name.clone(), DeclaredItem::Alias(alias))
            }
            // Nothing names an initializer, so it counts for its type alone.
            MemberItem::Initializer(_) | MemberItem::Nested(_) => continue,
        };
        // A generated member has the id of the declaration it comes from.
        if id != class.ast_id && !member.is_generated() {
            out.push(Declared {
                id,
                name,
                owner: Some(class),
                item,
            });
        }
    }
}

/// The name of `class`, empty for one recovered without a name.
fn type_name(class: &ClassItem) -> Name {
    class.name.clone().unwrap_or_else(|| Name::new(""))
}

impl Declared<'_> {
    /// Whether this declaration names a class or a type alias.
    pub(crate) fn is_type(&self) -> bool {
        matches!(self.item, DeclaredItem::Type(_) | DeclaredItem::Alias(_))
    }

    /// The supertypes a class names, or the type a type alias names. These
    /// remain available when semantic resolution cannot find the base.
    pub(crate) fn supertype_refs(&self) -> Vec<&TypeRef> {
        match self.item {
            DeclaredItem::Type(class) => class
                .superclass
                .iter()
                .chain(class.interfaces.iter())
                .collect(),
            DeclaredItem::Alias(alias) => vec![&alias.aliased_type],
            _ => Vec::new(),
        }
    }

    /// Whether this type can denote a SAM before or after a signature edit.
    pub(crate) fn may_be_interface(&self) -> bool {
        matches!(self.item, DeclaredItem::Alias(_))
            || matches!(self.item, DeclaredItem::Type(class) if class.kind == ClassKind::Interface)
    }

    /// The parameter types of a callable, including its type parameter bounds.
    /// A primary or canonical constructor can be represented by its class,
    /// and JVM accessors by the property or field they belong to.
    pub(crate) fn parameter_types(&self) -> Vec<&TypeRef> {
        let (params, type_params, receiver, context) = match self.item {
            DeclaredItem::Function(f) => (
                &*f.params,
                &*f.type_params,
                f.receiver_type.as_ref(),
                &*f.context_params,
            ),
            DeclaredItem::Constructor(c) => (&*c.params, &*c.type_params, None, &[][..]),
            DeclaredItem::Property(property) => {
                return property
                    .type_ref
                    .iter()
                    .filter(|_| property.is_var)
                    .chain(property.receiver_type.iter())
                    .chain(property.context_params.iter().map(|p| &p.type_ref))
                    .chain(property.type_params.iter().flat_map(|p| p.bounds.iter()))
                    .collect();
            }
            DeclaredItem::Field(field) if self.may_generate_accessors(field) => {
                return vec![&field.type_ref];
            }
            DeclaredItem::Type(class) => {
                return class
                    .record_components
                    .iter()
                    .map(|p| &p.type_ref)
                    .chain(
                        class
                            .members
                            .iter()
                            .filter_map(|member| match member {
                                MemberItem::Constructor(c) if c.ast_id == class.ast_id => Some(c),
                                _ => None,
                            })
                            .flat_map(|c| c.params.iter().map(|p| &p.type_ref)),
                    )
                    .chain(class.type_params.iter().flat_map(|p| p.bounds.iter()))
                    .collect();
            }
            _ => return Vec::new(),
        };
        params
            .iter()
            .chain(context)
            .map(|p| &p.type_ref)
            .chain(receiver)
            .chain(type_params.iter().flat_map(|p| p.bounds.iter()))
            .chain(
                self.owner
                    .iter()
                    .flat_map(|class| class.type_params.iter())
                    .flat_map(|p| p.bounds.iter()),
            )
            .collect()
    }

    /// Whether a Kotlin declaration has a value from which its type is inferred.
    pub(crate) fn has_inferred_value(&self) -> bool {
        match self.item {
            DeclaredItem::Function(f) => f.return_type.is_none() && f.has_expression_body,
            DeclaredItem::Property(p) => p.type_ref.is_none() && (p.has_value() || p.has_getter),
            _ => false,
        }
    }

    /// Every name another file can spell the declaration by, its own first:
    /// the JVM names of a Kotlin declaration, the Kotlin properties of a Java
    /// accessor, and the members generated from it. `facade` is the class
    /// that holds the file's top-level Kotlin declarations.
    pub(crate) fn spellings(&self, language: Language, facade: Option<&SmolStr>) -> Vec<SmolStr> {
        let mut names = vec![SmolStr::new(self.name.as_str())];
        match self.item {
            DeclaredItem::Type(class) => {
                names.extend(generated_methods(class));
                let components = class.record_components.iter();
                names.extend(components.map(|c| SmolStr::new(c.name.as_str())));
                if language.is_kotlin() {
                    names.extend(jvm_names::class(class).into_iter().map(|jvm| jvm.name));
                }
            }
            DeclaredItem::Function(function) => {
                names.extend(crate::spelling::kotlin_properties(function.name.as_str()));
                if language.is_kotlin() {
                    let jvm = jvm_names::function(function, self.container());
                    names.extend(jvm.into_iter().map(|jvm| jvm.name));
                }
            }
            DeclaredItem::Property(property) => {
                let jvm = jvm_names::property(property, self.container());
                names.extend(jvm.into_iter().map(|jvm| jvm.name));
            }
            DeclaredItem::Field(field) => {
                // An extension can generate a field's accessors, from an
                // annotation on the field or on its class.
                if self.may_generate_accessors(field) {
                    names.extend(generated_accessors(field.name.as_str()));
                }
            }
            DeclaredItem::EnumConstant => {
                // An exhaustive `switch` spells the other constants, and
                // neither the enum nor a constant it misses.
                let members = self.owner.iter().flat_map(|owner| &owner.members);
                names.extend(members.filter_map(|member| match member {
                    MemberItem::EnumConstant(c) => Some(SmolStr::new(c.name.as_str())),
                    _ => None,
                }));
            }
            DeclaredItem::Constructor(_) | DeclaredItem::Alias(_) | DeclaredItem::Other => {}
        }
        if self.owner.is_none()
            && matches!(
                self.item,
                DeclaredItem::Function(_) | DeclaredItem::Property(_)
            )
        {
            names.extend(facade.cloned());
        }
        names
    }

    /// The syntax that can reach the declaration without a name the word
    /// filter holds, if any.
    pub(crate) fn implicit_use(&self, language: Language) -> Option<ImplicitUse> {
        let DeclaredItem::Function(function) = self.item else {
            return None;
        };
        if language.is_kotlin() && function.modifiers.contains(Modifiers::OPERATOR) {
            return Some(ImplicitUse::KotlinOperator);
        }
        if self.owner.is_none()
            || !function.params.is_empty()
            || function.receiver_type.is_some()
            || function.modifiers.contains(Modifiers::STATIC)
        {
            return None;
        }
        match function.name.as_str() {
            "iterator" => Some(ImplicitUse::EnhancedFor),
            "close" => Some(ImplicitUse::TryWithResources),
            _ => None,
        }
    }

    /// Whether an extension can generate a field's accessors, from an
    /// annotation on the field or on the enclosing class.
    fn may_generate_accessors(&self, field: &FieldItem) -> bool {
        !field.annotations.is_empty() || self.owner.is_some_and(|o| !o.annotations.is_empty())
    }

    fn container(&self) -> Container {
        match self.owner.map(|owner| owner.kind) {
            None => Container::TopLevel,
            Some(ClassKind::Object) => Container::Object,
            Some(ClassKind::CompanionObject) => Container::Companion,
            Some(_) => Container::Class,
        }
    }
}

/// The instance methods the language generates for `class`: `copy` and each
/// `componentN` of a data class, and the accessors of a record. A static one,
/// such as an enum's `values`, is spelled with the class.
fn generated_methods(class: &ClassItem) -> impl Iterator<Item = SmolStr> {
    class.members.iter().filter_map(|member| match member {
        MemberItem::Method(f)
            if (f.ast_id == class.ast_id || member.is_generated())
                && !f.modifiers.contains(Modifiers::STATIC) =>
        {
            Some(SmolStr::new(f.name.as_str()))
        }
        _ => None,
    })
}

/// The accessors an extension can generate for a field `name`. A `boolean`
/// field `isOpen` gives `isOpen` and `setOpen`, and one of another type
/// `getIsOpen` and `setIsOpen`. The names don't depend on the type, which can
/// be what changed.
fn generated_accessors(name: &str) -> impl Iterator<Item = SmolStr> {
    let without_is = name
        .strip_prefix("is")
        .filter(|rest| rest.starts_with(|c: char| !c.is_ascii_lowercase()));
    [Some(name), without_is]
        .into_iter()
        .flatten()
        .flat_map(|base| {
            let mut chars = base.chars();
            let first = chars.next().map(|c| c.to_ascii_uppercase());
            let base: SmolStr = first.into_iter().chain(chars).collect();
            ["get", "is", "set", "with"].map(|prefix| format_smolstr!("{prefix}{base}"))
        })
}

/// The hash of each declaration of `tree`, the item tree of the diet or full
/// tree under `root`, index for index with [`declared`], and last the one of
/// [`FILE_SCOPE`].
pub(crate) fn hash_each(
    root: &SyntaxNode,
    tree: &ItemTree,
    language: Language,
) -> Arc<[(Name, DeclarationHash)]> {
    let declared = declared(tree);
    let nodes = DeclarationNodeTable::new(root, language);
    // The variables of one Java field declaration share its node.
    let mut at_node: FxHashMap<SyntaxNode, Vec<usize>> = FxHashMap::default();
    for (index, declaration) in declared.iter().enumerate() {
        if let Some(node) = nodes.get(declaration.id) {
            at_node.entry(node.clone()).or_default().push(index);
        }
    }
    let mut hashing = Hashing {
        declared: &declared,
        at_node,
        imports: Imports::of(tree, language),
        context: file_context(tree),
        open: Vec::new(),
        rest: Xxh3::new(),
        after_deprecated: false,
        hashes: vec![DeclarationHash(0); declared.len()],
    };
    walk_declarations(root, |_| false, |part| hashing.add(&part));
    let rest = DeclarationHash(hashing.rest.digest());
    let hashes = hashing.hashes;
    declared
        .into_iter()
        .zip(hashes)
        .map(|(declaration, hash)| (declaration.name, hash))
        .chain([(Name::new(FILE_SCOPE), rest)])
        .collect()
}

/// The hash of what decides the meaning of every declaration of a file: its
/// package, the imports that bind no one name, and its file annotations.
fn file_context(tree: &ItemTree) -> u64 {
    let mut hasher = Xxh3::new();
    let mut add = |value: &dyn std::fmt::Debug| hasher.update(format!("{value:?}").as_bytes());
    add(&tree.package);
    add(&tree.file_annotations);
    for import in &tree.imports {
        if bound_name(import).is_none() {
            add(import);
        }
    }
    hasher.digest()
}

/// The one name `import` binds, or `None` for one that binds all of a
/// package's, a class's or a module's.
fn bound_name(import: &ImportItem) -> Option<&Name> {
    match import {
        ImportItem::Named { path, alias } => alias.as_ref().or(path.last()),
        ImportItem::StaticNamed { member, alias, .. } => Some(alias.as_ref().unwrap_or(member)),
        ImportItem::Star { .. } | ImportItem::StaticStar { .. } | ImportItem::Module { .. } => None,
    }
}

/// The named imports of a file, by the word a token that uses one stands for.
struct Imports<'t> {
    by_word: FxHashMap<&'t str, u64>,
    language: Language,
    /// The kind of the last significant token, which tells a Kotlin
    /// destructuring from a call.
    previous: SyntaxKind,
}

impl<'t> Imports<'t> {
    fn of(tree: &'t ItemTree, language: Language) -> Self {
        let mut by_word: FxHashMap<&str, u64> = FxHashMap::default();
        for import in &tree.imports {
            if let Some(name) = bound_name(import) {
                let hash = xxhash_rust::xxh3::xxh3_64(format!("{import:?}").as_bytes());
                // Two imports can bind one name, in either order.
                let bound = by_word.entry(filter_word(name.as_str())).or_default();
                *bound = bound.wrapping_add(hash);
            }
        }
        Imports {
            by_word,
            language,
            previous: SyntaxKind::WHITESPACE,
        }
    }

    /// The hash of the imports `part` uses, by the word it spells or through
    /// a Kotlin operator, or `None` when it is no significant token or uses
    /// none.
    fn used_by(&mut self, part: &DeclarationPart<'_>) -> Option<u64> {
        let DeclarationPart::Token(token) = part else {
            return None;
        };
        if token.kind().is_trivia() {
            return None;
        }
        let previous = std::mem::replace(&mut self.previous, token.kind());
        if self.by_word.is_empty() {
            return None;
        }
        let imported = |word: &str| self.by_word.get(word).copied();
        let spelled = spelled_name(token.kind(), token.text()).map(filter_word);
        let called = self
            .language
            .is_kotlin()
            .then(|| called_words(previous, token.kind(), token.text()));
        spelled
            .and_then(imported)
            .into_iter()
            .chain(called.into_iter().flatten().filter_map(imported))
            .reduce(u64::wrapping_add)
    }
}

/// A declaration whose tokens the walk is visiting.
struct Open {
    node: SyntaxNode,
    /// The [`Declared`]s the node declares.
    declares: Vec<usize>,
    hash: Xxh3,
    /// What a declaration inside this one takes in from around it.
    context: u64,
}

/// The state of the one walk that hashes every declaration.
struct Hashing<'t> {
    declared: &'t [Declared<'t>],
    at_node: FxHashMap<SyntaxNode, Vec<usize>>,
    imports: Imports<'t>,
    context: u64,
    /// The declarations around the current position, the outermost first.
    open: Vec<Open>,
    /// The hash of what no declaration covers.
    rest: Xxh3,
    /// Whether a doc comment with a `@deprecated` tag is all that stands
    /// before the next declaration.
    after_deprecated: bool,
    hashes: Vec<DeclarationHash>,
}

impl Hashing<'_> {
    fn add(&mut self, part: &DeclarationPart<'_>) {
        match part {
            DeclarationPart::Enter(node) => self.enter(node),
            DeclarationPart::Leave(node) => self.leave(node),
            DeclarationPart::Body | DeclarationPart::Token(_) => {
                let Some(pieces) = part.hashed() else {
                    return;
                };
                self.after_deprecated = pieces[0] == DEPRECATED_MARKER;
                let imports = self.imports.used_by(part);
                if self.open.is_empty() {
                    add_pieces(&mut self.rest, pieces);
                }
                for open in &mut self.open {
                    add_pieces(&mut open.hash, pieces);
                    if let Some(imports) = imports {
                        open.hash.update(&imports.to_le_bytes());
                    }
                }
            }
        }
    }

    fn enter(&mut self, node: &SyntaxNode) {
        let Some(declares) = self.at_node.remove(node) else {
            return;
        };
        let around = match self.open.last() {
            Some(open) => open.context,
            None => {
                self.rest.update(b"\0declaration\0");
                self.context
            }
        };
        let mut hash = Xxh3::new();
        hash.update(&around.to_le_bytes());
        if std::mem::take(&mut self.after_deprecated) {
            hash.update(DEPRECATED_MARKER);
        }
        let is_type = declares
            .iter()
            .any(|&index| matches!(self.declared[index].item, DeclaredItem::Type(_)));
        let context = if is_type {
            self.header(node, hash.clone())
        } else {
            around
        };
        self.open.push(Open {
            node: node.clone(),
            declares,
            hash,
            context,
        });
    }

    fn leave(&mut self, node: &SyntaxNode) {
        if self.open.last().is_some_and(|open| open.node == *node)
            && let Some(open) = self.open.pop()
        {
            let hash = DeclarationHash(open.hash.digest());
            for index in open.declares {
                self.hashes[index] = hash;
            }
        }
    }

    /// The hash of the header of the type `node` declares, added to `hash`,
    /// which its members take in: the type without its body, its
    /// constructor's or record's parameters and the subtypes it permits.
    fn header(&mut self, node: &SyntaxNode, mut hash: Xxh3) -> u64 {
        // The main walk visits the same tokens again from here.
        let previous = self.imports.previous;
        let mut add = |part: &DeclarationPart<'_>| {
            if let Some(pieces) = part.hashed() {
                add_pieces(&mut hash, pieces);
                if let Some(imports) = self.imports.used_by(part) {
                    hash.update(&imports.to_le_bytes());
                }
            }
        };
        for child in node.children_with_tokens() {
            match child {
                rowan::NodeOrToken::Token(token) => add(&DeclarationPart::Token(&token)),
                rowan::NodeOrToken::Node(child) if !is_left_out_of_header(child.kind()) => {
                    walk_declarations(&child, |_| false, |part| add(&part));
                }
                rowan::NodeOrToken::Node(_) => {}
            }
        }
        self.imports.previous = previous;
        hash.digest()
    }
}

fn is_left_out_of_header(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::CLASS_BODY
            | SyntaxKind::ENUM_BODY
            | SyntaxKind::KT_CLASS_BODY
            | SyntaxKind::KT_PRIMARY_CONSTRUCTOR
            | SyntaxKind::PARAM_LIST
            | SyntaxKind::PERMITS_LIST
    )
}

fn add_pieces(hash: &mut Xxh3, pieces: [&[u8]; 2]) {
    for piece in pieces {
        hash.update(piece);
    }
}

#[cfg(test)]
mod tests {
    use vlie_salsa::{Language, TestDb};

    use super::super::{DeclarationHash, declaration_hashes, file_declaration_hash};
    use super::*;

    const JAVA: &str = "p/A.java";
    const KOTLIN: &str = "p/A.kt";

    fn hashes(path: &str, text: &str) -> (Arc<[(Name, DeclarationHash)]>, DeclarationHash) {
        let extension = path.rsplit_once('.').unwrap().1;
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at(path, text, Language::from_extension(extension));
        db.seal_workspace();
        let full = vlie_parser::queries::full_cst(db.db(), file).cst();
        let tree = vlie_def::queries::item_tree(db.db(), file);
        let each = declaration_hashes(db.db(), file);
        assert_eq!(
            each,
            hash_each(&full, tree, file.language(db.db())),
            "the diet tree hashes as the full tree: {text}"
        );
        (each, file_declaration_hash(db.db(), file))
    }

    /// The names whose hash the edit from `before` to `after` changes, after
    /// a check that the list changes exactly when the file's hash does.
    fn changed(path: &str, before: &str, after: &str) -> Vec<String> {
        let (old, old_file) = hashes(path, before);
        let (new, new_file) = hashes(path, after);
        assert_eq!(old == new, old_file == new_file, "{before} -> {after}");
        let mut names: Vec<String> = old
            .iter()
            .filter(|entry| !new.contains(entry))
            .chain(new.iter().filter(|entry| !old.contains(entry)))
            .map(|(name, _)| name.to_string())
            .collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    /// REQ-0734: the per-declaration hashes change exactly when the file's
    /// hash does, and name the declaration that changed and the types
    /// around it.
    #[test]
    fn an_edit_changes_the_hashes_of_what_it_declares() {
        let cases: &[(&str, &str, &str, &[&str])] = &[
            // Bodies, comments and white space.
            (
                JAVA,
                "class A { A() {} { f(); } int f() { return 1; } }",
                "class A { A() { f(); } { } /* c */ int  f() { return 2 + 3; } }",
                &[],
            ),
            (
                KOTLIN,
                "class A { init { f() }\n constructor() { f() }\n fun f() { g() } }",
                "class A { init { }\n constructor() { }\n fun f() { h() } }",
                &[],
            ),
            (
                KOTLIN,
                "val l = object : L { override fun on() { f() } }",
                "val l = object : L { override fun on() { g() } }",
                &[],
            ),
            // Signatures.
            (
                JAVA,
                "class A { class B { int f() { return 1; } int g() { return 1; } } int h; }",
                "class A { class B { long f() { return 1; } int g() { return 1; } } int h; }",
                &["A", "B", "f"],
            ),
            (
                JAVA,
                "class A { A() {} int f; } class C {}",
                "class A { A(int x) {} int f; } class C {}",
                &["A"],
            ),
            (
                JAVA,
                "class A { int a = 1, b; int c; }",
                "class A { int a = 2, b; int c; }",
                &["A", "a", "b"],
            ),
            (
                JAVA,
                "interface I { void f(); }",
                "interface I { void f(); void g(); }",
                &["I", "g"],
            ),
            (
                KOTLIN,
                "fun f() = 1\nval x = 1\ntypealias T = Int",
                "fun f() = 2\nval x = 1\ntypealias T = Long",
                &["T", "f"],
            ),
            (
                KOTLIN,
                "class A(val a: Int) { companion object { fun f() {} }\n fun g() {} }",
                "class A(val a: Int) { companion object { fun f(x: Int) {} }\n fun g() {} }",
                &["A", "Companion", "f"],
            ),
            (
                KOTLIN,
                "class A(val a: Int, val b: Int) { val c = 1 }",
                "class A(val a: Long, val b: Int) { val c = 1 }",
                &["A", "a"],
            ),
            // The header of a type counts for its members.
            (
                JAVA,
                "public class A { int f() { return 1; } int g; }",
                "class A { int f() { return 1; } int g; }",
                &["A", "f", "g"],
            ),
            (
                KOTLIN,
                "class A(x: Int) : B { fun f() {} }",
                "class A(x: Int) : C { fun f() {} }",
                &["A", "f"],
            ),
            (
                KOTLIN,
                "class A(val a: Int) : B",
                "class A(val a: Int) : C",
                &["A", "a"],
            ),
            // A constructor parameter or a record component doesn't.
            (
                JAVA,
                "record R(int a) { int f() { return 1; } }",
                "record R(long a) { int f() { return 1; } }",
                &["R"],
            ),
            // A `@deprecated` doc tag.
            (
                JAVA,
                "class A { /** Old. */ void f() {} void g() {} }",
                "class A { /** @deprecated */ void f() {} void g() {} }",
                &["A", "f"],
            ),
            // The order of two declarations changes neither.
            (
                KOTLIN,
                "fun f() {}\nfun g() {}",
                "fun g() {}\nfun f() {}",
                &[],
            ),
        ];
        for (path, before, after, names) in cases {
            assert_eq!(changed(path, before, after), *names, "{before} -> {after}");
        }
    }

    /// REQ-0734: moving a declaration changes the order of the list, as it
    /// changes the file's hash, and the hash of nothing at the top level.
    #[test]
    fn declarations_are_listed_in_source_order() {
        let declarations = [
            ("class A { fun a() {} }", "A"),
            ("fun f() {}", "f"),
            ("interface B", "B"),
            ("val p = 1", "p"),
            ("typealias T = Int", "T"),
        ];
        for (first, first_name) in declarations {
            for (second, second_name) in declarations {
                if first_name == second_name {
                    continue;
                }
                let forward = format!("{first}\n{second}");
                let backward = format!("{second}\n{first}");
                assert!(changed(KOTLIN, &forward, &backward).is_empty(), "{forward}");
                let (list, _) = hashes(KOTLIN, &forward);
                let at = |wanted: &str| list.iter().position(|(name, _)| name.as_str() == wanted);
                assert!(at(first_name) < at(second_name), "{forward}");
            }
        }
        let text = "class A { int a; class B { int b; } int c; } interface D {}";
        let (list, _) = hashes(JAVA, text);
        let names: Vec<&str> = list.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["A", "a", "B", "b", "c", "D", FILE_SCOPE]);
    }

    /// REQ-0734: an import counts for the declarations that spell the name it
    /// binds, so one that a body alone uses changes no declaration.
    #[test]
    fn an_import_counts_for_the_declarations_that_use_it() {
        let java = |imports: &str| {
            format!("{imports} class A {{ Foo f() {{ return new Bar(); }} int g; }}")
        };
        let kotlin = |imports: &str| {
            format!("{imports}\nfun f(a: A) = a + 1\nval d = 2\nfun g() {{ Bar() }}\n")
        };
        let cases: &[(&str, String, String, &[&str])] = &[
            (JAVA, java(""), java("import b.Bar;"), &[FILE_SCOPE]),
            (
                JAVA,
                java("import a.Foo;"),
                java("import b.Foo;"),
                &[FILE_SCOPE, "A", "f"],
            ),
            (
                JAVA,
                java(""),
                java("import b.*;"),
                &[FILE_SCOPE, "A", "f", "g"],
            ),
            (
                JAVA,
                java("package a;"),
                java("package b;"),
                &[FILE_SCOPE, "A", "f", "g"],
            ),
            (
                KOTLIN,
                kotlin(""),
                kotlin("import b.X as Bar"),
                &[FILE_SCOPE],
            ),
            (
                KOTLIN,
                kotlin("import b.plus"),
                kotlin("import c.plus"),
                &[FILE_SCOPE, "f"],
            ),
        ];
        for (path, before, after, names) in cases {
            assert_eq!(changed(path, before, after), *names, "{before} -> {after}");
        }
    }

    /// REQ-0734: an edit of a file's text gives the hashes of its new text.
    #[test]
    fn an_edit_in_one_database_hashes_the_new_text() {
        let (mut db, file) = TestDb::single_java("class A { int f() { return 1; } }");
        let before = declaration_hashes(db.db(), file);
        db.set_file_text(file, "class A { int f() { return 2; } }");
        assert_eq!(declaration_hashes(db.db(), file), before);
        db.set_file_text(file, "class A { long f() { return 2; } }");
        assert_ne!(declaration_hashes(db.db(), file), before);
    }

    /// REQ-0734: an idle flush of the memo budget evicts the hashes of all
    /// files but the last one used.
    #[test]
    fn a_memo_flush_evicts_the_hashes() {
        let logs = Arc::new(parking_lot::Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        let (first, _) = db.add_java("class A {}");
        let (last, _) = db.add_java("class B {}");
        let (edited, _) = db.add_java("class C {}");
        let mut hashed_again = |flush: bool| {
            if flush {
                crate::set_memo_capacity(db.db_mut(), vlie_common::MemoBudget::Flush);
            }
            declaration_hashes(db.db(), first);
            declaration_hashes(db.db(), last);
            // Salsa evicts when a revision starts.
            db.set_file_text(edited, "class C { int x; }");
            *logs.lock() = Some(Vec::new());
            declaration_hashes(db.db(), first);
            let queries = logs.lock().take().unwrap().join("\n");
            queries.contains("declaration_hashes(")
        };
        assert!(!hashed_again(false));
        assert!(hashed_again(true));
    }
}
