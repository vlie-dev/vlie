// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Monikers (ADR-0446, REQ-9852): a name for a declaration that is the same
//! in the project that declares it and in every project that uses it.
//!
//! The identifier is the JVM binary name of the type, then `#` and the
//! member's name, and for a method or constructor its erased parameter
//! descriptor, so overloads differ. A Kotlin declaration uses its JVM name,
//! because a Java consumer sees only that. A type variable erases to
//! `java/lang/Object` on both sides: a class file's generic signature names
//! the variable and not its bound, so erasing to the bound in source would
//! give the two sides different identifiers.

use std::borrow::Cow;

use rowan::TextSize;
use vlie_hir_queries::{DefKind, MemberId};
use vlie_item_tree::{FunctionItem, MemberItem, Modifiers, TypeRef, Visibility};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId, VlieDatabase};

mod erasure;
pub use erasure::{
    array_element_in, descriptor, erased_jvm_parameters, erased_parameters, is_box_of,
    kotlin_primitive, open_parameter_erasure, own_variable_erasure, parameter_erasure,
    primitive_letter, resolve_in, same_erasure, type_descriptor,
};
pub(crate) use erasure::{kotlin_function_descriptor, named_kotlin_function_arity};

use crate::navigation::{def_target, symbol_at, type_decl, use_at};

/// Whether a moniker is unique across projects or only in its document.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum MonikerUnique {
    /// A public or protected declaration, which other projects can name.
    Global,
    /// Any other declaration.
    Document,
}

/// Whether the moniker is taken at the declaration or at a use of it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum MonikerKind {
    /// At the declaration.
    Export,
    /// At a use.
    Import,
}

/// A moniker under the `jvm` scheme.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Moniker {
    /// The declaration's JVM identity.
    pub identifier: String,
    /// How far the identifier is unique.
    pub unique: MonikerUnique,
    /// Whether it is taken at the declaration.
    pub kind: MonikerKind,
}

/// The scheme every moniker uses.
pub const MONIKER_SCHEME: &str = "jvm";

/// The moniker of the type or member the name at `offset` declares or
/// names. A local has none, because no other document can name it.
pub fn moniker(db: &VlieDatabase, file: SourceFile, offset: TextSize) -> Option<Moniker> {
    if db.availability() < vlie_salsa::AvailabilityLevel::FullyParsed {
        return None;
    }
    let symbol = match symbol_at(db, file, offset)? {
        DefKind::TypeAlias(loc) => DefKind::Type(crate::navigation::alias_class(db, file, loc)?),
        symbol => symbol,
    };
    let (identifier, visibility) = identity(db, crate::navigation::symbol_view(db, file), &symbol)?;
    let parse = vlie_parse_queries::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let token = use_at(&root, offset)?;
    let at_declaration = def_target(db, &symbol).is_some_and(|t| {
        vlie_salsa::same_declaring_file(db, t.file, file.file_id(db))
            && t.focus_range == token.text_range()
    });
    Some(Moniker {
        identifier,
        unique: match visibility {
            Visibility::Public | Visibility::Protected => MonikerUnique::Global,
            _ => MonikerUnique::Document,
        },
        kind: if at_declaration {
            MonikerKind::Export
        } else {
            MonikerKind::Import
        },
    })
}

/// A symbol's moniker identifier and the visibility its uniqueness follows.
/// A library member's index counts the members of the copy `view` reads
/// (ADR-0620).
pub fn identity<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    symbol: &DefKind<'db>,
) -> Option<(String, Visibility)> {
    let (owner, member) = match symbol {
        DefKind::Type(tid) => (*tid, None),
        DefKind::Function(m)
        | DefKind::Field(m)
        | DefKind::Property(m)
        | DefKind::Constructor(m) => (m.owner, Some(*m)),
        _ => return None,
    };
    if matches!(owner.origin(db), DeclOrigin::Schema { .. }) {
        return None;
    }
    let decl = type_decl(db, view, owner);
    let mut identifier = platform_binary_name(db, owner, view.target_platform(db));
    let mut visibility = decl.visibility(db);
    if let Some(member) = member {
        let found = decl.member(db, member.index)?;
        visibility = found.visibility;
        identifier.push('#');
        match symbol {
            DefKind::Constructor(_) => identifier.push_str(vlie_item_tree::CONSTRUCTOR_NAME),
            _ => identifier.push_str(found.name.as_str()),
        }
        if matches!(symbol, DefKind::Function(_) | DefKind::Constructor(_)) {
            identifier.push('(');
            if let Some(parameters) = decl
                .jvm_member_descriptor(member.index)
                .and_then(|descriptor| descriptor.strip_prefix('('))
                .and_then(|descriptor| descriptor.split_once(')'))
                .map(|(parameters, _)| parameters)
            {
                // The enclosing instance is a mandated JVM parameter, not
                // part of the constructor's callable signature in either
                // language. Keep its source and classfile monikers equal.
                let mut parameters = parameters;
                if matches!(symbol, DefKind::Constructor(_))
                    && let Some(stub) = decl.class_stub()
                {
                    if stub.kind == vlie_binary_declarations::class_stub::ClassKind::Enum {
                        parameters = parameters
                            .strip_prefix("Ljava/lang/String;I")
                            .unwrap_or(parameters);
                    } else if stub.is_inner
                        && let Some(outer) = &stub.enclosing_class
                    {
                        let prefix = format!("L{};", outer.replace('.', "/"));
                        parameters = parameters.strip_prefix(&prefix).unwrap_or(parameters);
                    }
                }
                identifier.push_str(parameters);
            } else {
                for param in jvm_param_type_refs(db, view, owner, member.index) {
                    if let Some(erased) = parameter_erasure(db, owner, member.index, &param) {
                        identifier.push_str(&erased);
                    } else {
                        descriptor(db, owner, &param, &mut identifier);
                    }
                }
            }
            identifier.push(')');
        }
    }
    Some((identifier, visibility))
}

/// `tid`'s JVM binary name in internal form: `p/Outer$Inner`.
pub fn binary_name(db: &dyn Db, tid: TypeId<'_>) -> String {
    platform_binary_name(db, tid, vlie_salsa::TargetPlatform::Jvm)
}

fn platform_binary_name(
    db: &dyn Db,
    tid: TypeId<'_>,
    platform: vlie_salsa::TargetPlatform,
) -> String {
    let fqn = tid.fqn(db);
    let dotted = if fqn.package.is_empty() {
        fqn.class_path.join(".")
    } else {
        format!("{}.{}", fqn.package, fqn.class_path.join("."))
    };
    let mapped = vlie_declaration_types::jvm_mapped_name(&dotted, platform);
    if mapped != dotted {
        return jvm_binary_name(mapped);
    }
    let mut out = fqn.package.replace('.', "/");
    if !out.is_empty() {
        out.push('/');
    }
    out.push_str(&fqn.class_path.join("$"));
    out
}

/// The binary name of the JVM class a Kotlin built-in maps to, dotted as
/// `java.util.Map.Entry`: its package is the segments before the first
/// capitalized one, and a nested class follows a `$`, so the name is
/// `java/util/Map$Entry`.
pub fn jvm_binary_name(dotted: &str) -> String {
    let mut package = Vec::new();
    let mut classes = Vec::new();
    for segment in dotted.split('.') {
        if classes.is_empty() && segment.starts_with(|c: char| c.is_ascii_lowercase()) {
            package.push(segment);
        } else {
            classes.push(segment);
        }
    }
    let mut out = package.join("/");
    if !out.is_empty() {
        out.push('/');
    }
    out.push_str(&classes.join("$"));
    out
}

/// The parameter types that member `index` of `owner` takes at a call that
/// names its receiver: from the item tree for a source type, and from the
/// class file for a library one. A Kotlin extension compiles its receiver to
/// its first parameter.
pub fn param_type_refs<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: u32,
) -> Vec<TypeRef> {
    if let Some(function) = declared_function(db, MemberId::new(owner, index)) {
        return called_types(&function).cloned().collect();
    }
    let DeclOrigin::Source(file) = owner.origin(db) else {
        return type_decl(db, view, owner)
            .member_param_type_refs(db, index)
            .into_vec();
    };
    let Some(source) = db.lookup_file(file) else {
        return Vec::new();
    };
    let tree = vlie_item_tree::queries::item_tree(db, source);
    let class = vlie_declaration_index::class_item_for_fqn(tree, &owner.fqn(db));
    match class.and_then(|class| class.members.get(index as usize)) {
        Some(MemberItem::Constructor(c)) => c.params.iter().map(|p| p.type_ref.clone()).collect(),
        _ => Vec::new(),
    }
}

/// The parameter types of the JVM method of member `index` of `owner`, as its
/// class file lists them. Beside those of [`param_type_refs`], a Kotlin
/// function has its context parameters there and what the compiler adds.
pub fn jvm_param_type_refs<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: u32,
) -> Vec<TypeRef> {
    match declared_function(db, MemberId::new(owner, index)) {
        Some(function) => {
            let mut types = written_types(&function);
            types.extend(compiler_types(db, view, owner, &function));
            types
        }
        None => param_type_refs(db, view, owner, index),
    }
}

/// The function that the source declares as `member`: in a class, in a body,
/// or at the top level of a file, whose facade counts the file's items
/// (ADR-0455).
pub fn declared_function<'db>(
    db: &'db dyn Db,
    member: MemberId<'db>,
) -> Option<Cow<'db, FunctionItem>> {
    if let Some(MemberItem::Method(function)) = crate::navigation::body_member_item(db, member) {
        return Some(Cow::Owned(function));
    }
    let DeclOrigin::Source(file) = member.owner.origin(db) else {
        return None;
    };
    let tree = vlie_item_tree::queries::item_tree(db, db.lookup_file(file)?);
    let index = member.index as usize;
    let Some(class) = vlie_declaration_index::class_item_for_fqn(tree, &member.owner.fqn(db))
    else {
        return match tree.items.get(index)? {
            vlie_item_tree::Item::Function(function) => Some(Cow::Borrowed(function)),
            _ => None,
        };
    };
    match class.members.get(index)? {
        MemberItem::Method(function) => Some(Cow::Borrowed(function)),
        _ => None,
    }
}

/// The types of the receiver and the value parameters of `function`.
fn called_types(function: &FunctionItem) -> impl Iterator<Item = &TypeRef> {
    let values = function.params.iter().map(|p| &p.type_ref);
    function.receiver_type.iter().chain(values)
}

/// The types that `function` writes for what it takes, in the order of the
/// JVM: the context parameters, the receiver and the value parameters.
pub fn written_types(function: &FunctionItem) -> Vec<TypeRef> {
    let context = function.context_params.iter().map(|p| &p.type_ref);
    context.chain(called_types(function)).cloned().collect()
}

/// The types of the parameters that the Kotlin compiler puts behind the
/// written ones: the continuation of a `suspend` function. Empty for a
/// function in a body, whose class has no JVM projection.
pub fn compiler_types<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    function: &FunctionItem,
) -> Vec<TypeRef> {
    // The compiler adds parameters to no other function, and the projection
    // of a file reads more than its declarations.
    if !function.modifiers.contains(Modifiers::SUSPEND) {
        return Vec::new();
    }
    let method = || {
        let DeclOrigin::Source(file) = owner.origin(db) else {
            return None;
        };
        let tree = vlie_declaration_index::declarations_in(db, view.jvm(), db.lookup_file(file)?);
        let class = vlie_declaration_index::class_item_for_fqn(tree, &owner.fqn(db))?;
        // The overloads of `@JvmOverloads` follow the method they copy.
        class.members.iter().find_map(|member| match member {
            MemberItem::Method(method) if method.ast_id == function.ast_id => Some(method),
            _ => None,
        })
    };
    let written = function.context_params.len() + called_types(function).count();
    method()
        .map(|method| method.params.iter().skip(written))
        .into_iter()
        .flatten()
        .map(|parameter| parameter.type_ref.clone())
        .collect()
}
