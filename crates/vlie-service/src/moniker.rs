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
use vlie_def::{FunctionItem, MemberItem, Modifiers, TypeRef, Visibility};
use vlie_hir::{DefKind, MemberId};
use vlie_parser::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId, VlieDatabase};

mod erasure;
pub(crate) use erasure::{
    array_element_in, descriptor, erased_jvm_parameters, erased_parameters, is_box_of,
    kotlin_function_descriptor, kotlin_primitive, named_kotlin_function_arity,
    open_parameter_erasure, own_variable_erasure, parameter_erasure, primitive_letter, resolve_in,
    same_erasure, type_descriptor,
};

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
    let parse = vlie_parser::queries::full_cst(db, file);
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

/// The moniker of the name at `offset` in a library document: the library
/// symbol it declares or names, which the workspace imports (ADR-0458).
pub fn library_moniker(
    db: &dyn Db,
    document: &crate::library::LibraryDocument,
    offset: TextSize,
) -> Option<Moniker> {
    let (symbol, _) = crate::library::library_symbol_at(db, document, offset)?;
    let view = crate::library::document_view(db, document)?;
    let (identifier, visibility) = identity(db, view, &symbol)?;
    Some(Moniker {
        identifier,
        unique: match visibility {
            Visibility::Public | Visibility::Protected => MonikerUnique::Global,
            _ => MonikerUnique::Document,
        },
        kind: MonikerKind::Import,
    })
}

/// A symbol's moniker identifier and the visibility its uniqueness follows.
/// A library member's index counts the members of the copy `view` reads
/// (ADR-0620).
pub(crate) fn identity<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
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
            DefKind::Constructor(_) => identifier.push_str(vlie_def::CONSTRUCTOR_NAME),
            _ => identifier.push_str(found.name.as_str()),
        }
        if matches!(symbol, DefKind::Function(_) | DefKind::Constructor(_)) {
            identifier.push('(');
            for param in jvm_param_type_refs(db, view, owner, member.index) {
                descriptor(db, owner, &param, &mut identifier);
            }
            identifier.push(')');
        }
    }
    Some((identifier, visibility))
}

/// `tid`'s JVM binary name in internal form: `p/Outer$Inner`.
pub(crate) fn binary_name(db: &dyn Db, tid: TypeId<'_>) -> String {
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
    let mapped = vlie_def::jvm_mapped_name(&dotted, platform);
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
pub(crate) fn jvm_binary_name(dotted: &str) -> String {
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
pub(crate) fn param_type_refs<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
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
    let tree = vlie_def::queries::item_tree(db, source);
    let class = vlie_def::class_item_for_fqn(tree, &owner.fqn(db));
    match class.and_then(|class| class.members.get(index as usize)) {
        Some(MemberItem::Constructor(c)) => c.params.iter().map(|p| p.type_ref.clone()).collect(),
        _ => Vec::new(),
    }
}

/// The parameter types of the JVM method of member `index` of `owner`, as its
/// class file lists them. Beside those of [`param_type_refs`], a Kotlin
/// function has its context parameters there and what the compiler adds.
pub(crate) fn jvm_param_type_refs<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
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
pub(crate) fn declared_function<'db>(
    db: &'db dyn Db,
    member: MemberId<'db>,
) -> Option<Cow<'db, FunctionItem>> {
    if let Some(MemberItem::Method(function)) = crate::navigation::body_member_item(db, member) {
        return Some(Cow::Owned(function));
    }
    let DeclOrigin::Source(file) = member.owner.origin(db) else {
        return None;
    };
    let tree = vlie_def::queries::item_tree(db, db.lookup_file(file)?);
    let index = member.index as usize;
    let Some(class) = vlie_def::class_item_for_fqn(tree, &member.owner.fqn(db)) else {
        return match tree.items.get(index)? {
            vlie_def::Item::Function(function) => Some(Cow::Borrowed(function)),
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
pub(crate) fn written_types(function: &FunctionItem) -> Vec<TypeRef> {
    let context = function.context_params.iter().map(|p| &p.type_ref);
    context.chain(called_types(function)).cloned().collect()
}

/// The types of the parameters that the Kotlin compiler puts behind the
/// written ones: the continuation of a `suspend` function. Empty for a
/// function in a body, whose class has no JVM projection.
pub(crate) fn compiler_types<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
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
        let tree = vlie_def::declarations_in(db, view.jvm(), db.lookup_file(file)?);
        let class = vlie_def::class_item_for_fqn(tree, &owner.fqn(db))?;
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

#[cfg(test)]
mod compiled_tests;

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    /// A Kotlin built-in's JVM class name puts a nested class after `$`.
    #[test]
    fn a_mapped_name_is_a_binary_name() {
        assert_eq!(jvm_binary_name("java.lang.Object"), "java/lang/Object");
        assert_eq!(
            jvm_binary_name("java.util.Map.Entry"),
            "java/util/Map$Entry"
        );
        assert_eq!(
            jvm_binary_name("java.lang.annotation.Annotation"),
            "java/lang/annotation/Annotation"
        );
    }

    fn at(text: &str, needle: &str, nth: usize) -> TextSize {
        TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
    }

    #[test]
    fn a_method_moniker_names_its_class_and_descriptor() {
        // Local types only: the test database has no JDK to resolve
        // `String` against.
        let lib = "package p;\npublic class Lib {\n  public static class In {}\n  \
                   public <T> void take(int n, In s, In[] all, T any) {}\n  void hidden() {}\n}";
        let user = "package q;\nimport p.Lib;\nclass User { void f(Lib lib, Lib.In in) { lib.take(1, in, null, in); } }";
        let mut db = TestDb::new();
        let lib_file = db.add_java(lib).0;
        let user_file = db.add_java(user).0;
        db.seal_workspace();
        let declared = moniker(db.db(), lib_file, at(lib, "take", 0)).unwrap();
        assert_eq!(
            declared.identifier,
            "p/Lib#take(ILp/Lib$In;[Lp/Lib$In;Ljava/lang/Object;)"
        );
        assert_eq!(declared.unique, MonikerUnique::Global);
        assert_eq!(declared.kind, MonikerKind::Export);
        // The same identifier at a use, in another file.
        let used = moniker(db.db(), user_file, at(user, "take", 0)).unwrap();
        assert_eq!(used.identifier, declared.identifier);
        assert_eq!(used.kind, MonikerKind::Import);
        let hidden = moniker(db.db(), lib_file, at(lib, "hidden", 0)).unwrap();
        assert_eq!(hidden.unique, MonikerUnique::Document);
    }

    #[test]
    fn a_kotlin_member_uses_jvm_names() {
        let text = "package k\nclass Box {\n  fun put(n: Int, m: Int?, b: Box) {}\n}";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let found = moniker(db.db(), file, at(text, "put", 0)).unwrap();
        assert_eq!(found.identifier, "k/Box#put(ILjava/lang/Integer;Lk/Box;)");
    }

    /// A Kotlin extension compiles its receiver to its first parameter, so
    /// two extensions that differ only by receiver get two monikers.
    #[test]
    fn a_kotlin_extension_moniker_names_its_receiver() {
        let text =
            "package k\nclass Box\nclass Bag\nfun Box.shout(n: Int) {}\nfun Bag.shout(n: Int) {}";
        let mut db = TestDb::new();
        let file = db
            .add_file_at("k/Ext.kt", text, vlie_salsa::Language::Kotlin)
            .0;
        db.seal_workspace();
        let box_shout = moniker(db.db(), file, at(text, "shout", 0)).unwrap();
        assert_eq!(box_shout.identifier, "k/ExtKt#shout(Lk/Box;I)");
        let bag_shout = moniker(db.db(), file, at(text, "shout", 1)).unwrap();
        assert_eq!(bag_shout.identifier, "k/ExtKt#shout(Lk/Bag;I)");
    }

    #[test]
    fn kotlin_arrays_typealiases_and_function_arity_match_jvm_descriptors() {
        let text = "package k\n\
                    typealias Num = Int\n\
                    typealias MaybeInt = Int?\n\
                    typealias Ints = Array<Int>\n\
                    typealias Boxed<A> = Array<A>\n\
                    typealias Callback = (Int) -> Unit\n\
                    class Box {\n\
                      fun take(\n\
                        a: IntArray,\n\
                        b: Array<Int>,\n\
                        c: Num,\n\
                        d: Num?,\n\
                        e: MaybeInt,\n\
                        f: Ints,\n\
                        g: Boxed<Num>,\n\
                        h: Callback,\n\
                        fn1: kotlin.Function1<Int, Int>,\n\
                        sfn1: kotlin.coroutines.SuspendFunction1<Int, Int>,\n\
                        s: suspend (Int) -> Int,\n\
                        many: (Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int) -> Unit,\n\
                        manySuspend: suspend (Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int) -> Unit\n\
                      ) {}\n\
                    }";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let found = moniker(db.db(), file, at(text, "take", 0)).unwrap();
        assert_eq!(
            found.identifier,
            "k/Box#take([I[Ljava/lang/Integer;ILjava/lang/Integer;Ljava/lang/Integer;[Ljava/lang/Integer;[Ljava/lang/Integer;Lkotlin/jvm/functions/Function1;Lkotlin/jvm/functions/Function1;Lkotlin/jvm/functions/Function2;Lkotlin/jvm/functions/Function2;Lkotlin/jvm/functions/FunctionN;Lkotlin/jvm/functions/FunctionN;)"
        );
    }
}
