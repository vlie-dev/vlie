// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The hash of each declaration of a file, and every name that other files
//! spell the declaration by.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::{SmolStr, format_smolstr};
use vlie_common::{Language, SyntaxKind};
use vlie_def::jvm_names::{self, Container};
use vlie_def::{
    ClassItem, ClassKind, ConstructorItem, DeclarationNodeTable, FieldItem, FileAstId,
    FunctionItem, ImportItem, Item, ItemTree, MemberItem, Modifiers, Name, PropertyItem,
    TypeAliasItem, TypeRef,
};
use vlie_parser::SyntaxNode;
use vlie_resolve::word_filter::{called_words, filter_word, spelled_name};
use vlie_resolve::{DeclarationPart, walk_declarations};
use xxhash_rust::xxh3::Xxh3;

use super::{DEPRECATED_MARKER, DeclarationHash, hashed};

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
    /// The enclosing types around this declaration, outermost to innermost.
    owners: Vec<&'t ClassItem>,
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
            owners: Vec::new(),
            item,
        });
    }
    out
}

/// Add the top-level type `class` to `out`, and all that is declared in it.
fn declare_type<'t>(class: &'t ClassItem, out: &mut Vec<Declared<'t>>) {
    enum Step<'t> {
        Type(&'t ClassItem, Vec<&'t ClassItem>),
        Member(Vec<&'t ClassItem>, &'t MemberItem),
    }
    let mut steps = vec![Step::Type(class, Vec::new())];
    while let Some(step) = steps.pop() {
        let (owners, member) = match step {
            Step::Member(owners, MemberItem::Nested(nested)) => {
                steps.push(Step::Type(nested, owners));
                continue;
            }
            Step::Type(class, owners) => {
                let mut inner_owners = owners.clone();
                inner_owners.push(class);
                out.push(Declared {
                    id: class.ast_id,
                    name: type_name(class),
                    owners,
                    item: DeclaredItem::Type(class),
                });
                let members = class.members.iter().rev();
                steps.extend(members.map(|member| Step::Member(inner_owners.clone(), member)));
                continue;
            }
            Step::Member(owners, member) => (owners, member),
        };
        let Some(&class) = owners.last() else {
            continue;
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
                owners,
                item,
            });
        }
    }
}

/// The name of `class`, empty for one recovered without a name.
fn type_name(class: &ClassItem) -> Name {
    class.name.clone().unwrap_or_else(|| Name::new(""))
}

impl<'t> Declared<'t> {
    /// Whether this declaration names a class or a type alias.
    pub(crate) fn is_type(&self) -> bool {
        matches!(self.item, DeclaredItem::Type(_) | DeclaredItem::Alias(_))
    }

    /// Whether this declaration is a type alias.
    pub(crate) fn is_alias(&self) -> bool {
        matches!(self.item, DeclaredItem::Alias(_))
    }

    /// The declared type(s) of a workspace member or record component, for
    /// widening from a changed type header to members typed with it.
    pub(crate) fn declared_types(&self) -> Vec<&TypeRef> {
        match self.item {
            DeclaredItem::Function(function) => function.return_type.iter().collect(),
            DeclaredItem::Property(property) => property
                .type_ref
                .iter()
                .chain(
                    property
                        .accessors
                        .iter()
                        .filter_map(|accessor| accessor.return_type.as_ref()),
                )
                .chain(
                    property
                        .explicit_field
                        .iter()
                        .filter_map(|field| field.type_ref.as_ref()),
                )
                .collect(),
            DeclaredItem::Field(field) => vec![&field.type_ref],
            DeclaredItem::Type(class) => class
                .record_components
                .iter()
                .map(|component| &component.type_ref)
                .collect(),
            _ => Vec::new(),
        }
    }

    fn owner(&self) -> Option<&'t ClassItem> {
        self.owners.last().copied()
    }

    /// The type parameters in scope for [`Self::declared_types`], from
    /// innermost to outermost, respecting static/inner nesting boundaries
    /// and shadowing by inner type parameters of the same name.
    pub(crate) fn type_params(&self, language: Language) -> Vec<&'t vlie_def::TypeParam> {
        let mut params = Vec::new();
        let mut seen: FxHashSet<&'t str> = FxHashSet::default();
        let mut add = |scope: &'t [vlie_def::TypeParam]| {
            for param in scope {
                if seen.insert(param.name.as_str()) {
                    params.push(param);
                }
            }
        };
        let sees_owners = match self.item {
            DeclaredItem::Function(function) => {
                add(&function.type_params);
                !function.modifiers.contains(Modifiers::STATIC)
            }
            DeclaredItem::Property(property) => {
                add(&property.type_params);
                true
            }
            DeclaredItem::Field(field) => !field.modifiers.contains(Modifiers::STATIC),
            DeclaredItem::Type(class) => {
                add(&class.type_params);
                self.owner()
                    .is_some_and(|parent| class_sees_enclosing_type_params(class, parent, language))
            }
            _ => return params,
        };
        if !sees_owners {
            return params;
        }
        let mut index = self.owners.len();
        while index > 0 {
            index -= 1;
            let current = self.owners[index];
            add(&current.type_params);
            if index > 0 {
                let parent = self.owners[index - 1];
                if !class_sees_enclosing_type_params(current, parent, language) {
                    break;
                }
            }
        }
        params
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
        let mut types: Vec<&TypeRef> = match self.item {
            DeclaredItem::Function(function) => function
                .params
                .iter()
                .chain(function.context_params.iter())
                .map(|p| &p.type_ref)
                .chain(function.receiver_type.iter())
                .chain(function.type_params.iter().flat_map(|p| p.bounds.iter()))
                .collect(),
            DeclaredItem::Constructor(constructor) => constructor
                .params
                .iter()
                .map(|p| &p.type_ref)
                .chain(constructor.type_params.iter().flat_map(|p| p.bounds.iter()))
                .collect(),
            DeclaredItem::Property(property) => property
                .type_ref
                .iter()
                .filter(|_| property.is_var)
                .chain(property.receiver_type.iter())
                .chain(property.context_params.iter().map(|p| &p.type_ref))
                .chain(property.type_params.iter().flat_map(|p| p.bounds.iter()))
                .collect(),
            DeclaredItem::Field(field) if self.may_generate_accessors(field) => {
                vec![&field.type_ref]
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
        // Every member callable can take a type variable bounded by the
        // functional interface, including a projected property or field setter.
        types.extend(
            self.owner()
                .iter()
                .flat_map(|class| class.type_params.iter())
                .flat_map(|p| p.bounds.iter()),
        );
        types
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
                if let Some(owner) = self.owner() {
                    names.extend(owner.members.iter().filter_map(|member| match member {
                        MemberItem::EnumConstant(c) => Some(SmolStr::new(c.name.as_str())),
                        _ => None,
                    }));
                }
            }
            DeclaredItem::Constructor(_) | DeclaredItem::Alias(_) | DeclaredItem::Other => {}
        }
        if self.owner().is_none()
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
        if self.owner().is_none()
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
        !field.annotations.is_empty() || self.owner().is_some_and(|o| !o.annotations.is_empty())
    }

    fn container(&self) -> Container {
        match self.owner().map(|owner| owner.kind) {
            None => Container::TopLevel,
            Some(ClassKind::Object) => Container::Object,
            Some(ClassKind::CompanionObject) => Container::Companion,
            Some(_) => Container::Class,
        }
    }
}

/// Whether `nested` declared directly in `parent` can see `parent`'s type
/// parameters.
fn class_sees_enclosing_type_params(
    nested: &ClassItem,
    parent: &ClassItem,
    language: Language,
) -> bool {
    if language.is_kotlin() {
        nested.modifiers.contains(Modifiers::INNER)
    } else {
        !nested.modifiers.contains(Modifiers::STATIC)
            && !nested.kind.is_implicitly_static_as_member()
            && !parent.kind.member_types_are_implicitly_static()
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

/// The per-declaration hashes of a file together with the header hash of each
/// type or type alias, index for index with [`declared`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HashedDeclarations {
    pub(crate) hashes: Arc<[(Name, DeclarationHash)]>,
    pub(crate) headers: Arc<[Option<DeclarationHash>]>,
}

/// The hash of each declaration of `tree`, the item tree of the diet or full
/// tree under `root`, index for index with [`declared`] (ending with
/// [`FILE_SCOPE`]), together with the header hash of each type or type alias
/// (`None` for non-types), index for index.
pub(crate) fn hash_each_with_headers(
    root: &SyntaxNode,
    tree: &ItemTree,
    language: Language,
) -> HashedDeclarations {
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
        headers: vec![None; declared.len()],
    };
    walk_declarations(root, |_| false, |part| hashing.add(&part));
    let rest = DeclarationHash(hashing.rest.digest());
    let hashes = hashing.hashes;
    let headers = hashing.headers;
    let each = declared
        .into_iter()
        .zip(hashes)
        .map(|(declaration, hash)| (declaration.name, hash))
        .chain([(Name::new(FILE_SCOPE), rest)])
        .collect();
    HashedDeclarations {
        hashes: each,
        headers: headers.into(),
    }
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
    headers: Vec<Option<DeclarationHash>>,
}

impl Hashing<'_> {
    fn add(&mut self, part: &DeclarationPart<'_>) {
        match part {
            DeclarationPart::Enter(node) => self.enter(node),
            DeclarationPart::Leave(node) => self.leave(node),
            DeclarationPart::Body | DeclarationPart::Token(_) => {
                let Some(pieces) = hashed(part) else {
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
            let header = self.header(node, hash.clone());
            for &index in &declares {
                if matches!(self.declared[index].item, DeclaredItem::Type(_)) {
                    self.headers[index] = Some(DeclarationHash(header));
                }
            }
            header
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
                if matches!(self.declared[index].item, DeclaredItem::Alias(_)) {
                    self.headers[index] = Some(hash);
                }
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
            if let Some(pieces) = hashed(part) {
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
mod tests;
