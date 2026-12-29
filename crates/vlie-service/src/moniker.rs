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

use std::fmt::Write;

use rowan::TextSize;
use vlie_def::{MemberItem, PrimitiveType, TypeRef, Visibility};
use vlie_hir::DefKind;
use vlie_parser::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};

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
pub fn moniker(db: &dyn Db, file: SourceFile, offset: TextSize) -> Option<Moniker> {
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
            for param in param_type_refs(db, view, owner, member.index) {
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

/// The declared parameter types of member `index` of `owner`: from the item
/// tree for a source type, and from the class file for a library one.
pub(crate) fn param_type_refs<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: u32,
) -> Vec<TypeRef> {
    if let Some(MemberItem::Method(f)) =
        crate::navigation::body_member_item(db, vlie_hir::MemberId::new(owner, index))
    {
        return f
            .receiver_type
            .into_iter()
            .chain(f.params.iter().map(|p| p.type_ref.clone()))
            .collect();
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
    // A Kotlin extension compiles its receiver to its first parameter.
    let function = |f: &vlie_def::FunctionItem| {
        f.receiver_type
            .iter()
            .cloned()
            .chain(f.params.iter().map(|p| p.type_ref.clone()))
            .collect()
    };
    let Some(class) = vlie_def::class_item_for_fqn(tree, &owner.fqn(db)) else {
        // A member of a file's facade is a top-level function, whose
        // parameters tell its overloads apart (ADR-0455).
        return match tree.items.get(index as usize) {
            Some(vlie_def::Item::Function(f)) => function(f),
            _ => Vec::new(),
        };
    };
    match class.members.get(index as usize) {
        Some(MemberItem::Method(f)) => function(f),
        Some(MemberItem::Constructor(c)) => c.params.iter().map(|p| p.type_ref.clone()).collect(),
        _ => Vec::new(),
    }
}

/// The type `ty` is an array of, or `ty` itself, with the number of array
/// dimensions around it.
pub(crate) fn array_element(ty: &TypeRef) -> (&TypeRef, usize) {
    let mut element = ty;
    let mut dimensions = 0;
    loop {
        element = match element {
            TypeRef::Annotated { inner, .. } | TypeRef::DefinitelyNonNull(inner) => inner,
            TypeRef::Array { element, .. } => {
                dimensions += 1;
                element
            }
            _ => return (element, dimensions),
        };
    }
}

/// The erased descriptor of each parameter of member `index` of `owner`,
/// `None` for a parameter whose type is a type variable or an array of one,
/// which an override may give any type.
pub(crate) fn param_erasures<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: u32,
) -> Vec<Option<String>> {
    param_type_refs(db, view, owner, index)
        .iter()
        .map(|ty| open_parameter_erasure(db, owner, ty))
        .collect()
}

/// Erase a parameter type, leaving type variables open for override checks.
pub(crate) fn open_parameter_erasure(
    db: &dyn Db,
    owner: TypeId<'_>,
    ty: &TypeRef,
) -> Option<String> {
    let variable = match array_element(ty).0 {
        TypeRef::TypeVariable { .. } => true,
        named @ TypeRef::Named { .. } => resolve_in(db, owner, named).is_none(),
        _ => false,
    };
    (!variable).then(|| {
        let mut out = String::new();
        descriptor(db, owner, ty, &mut out);
        out
    })
}

/// The parameters of member `index` of `owner` as the JVM tells two methods
/// apart (JLS 8.4.2): each with its erasure, a type variable's being its
/// leftmost bound or `Object`, or `None` where it doesn't resolve.
pub(crate) fn erased_parameters<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: u32,
) -> Vec<(Option<String>, TypeRef)> {
    param_type_refs(db, view, owner, index)
        .into_iter()
        .map(|ty| (parameter_erasure(db, owner, index, &ty), ty))
        .collect()
}

/// Erase a parameter type in its member's scope, including a type
/// variable's leftmost bound or Object.
pub(crate) fn parameter_erasure(
    db: &dyn Db,
    owner: TypeId<'_>,
    index: u32,
    ty: &TypeRef,
) -> Option<String> {
    open_parameter_erasure(db, owner, ty).or_else(|| {
        let (element, dimensions) = array_element(ty);
        let (TypeRef::Named { name, .. } | TypeRef::TypeVariable { name, .. }) = element else {
            return None;
        };
        let bound = type_variable_erasure(db, owner, index, name.as_str())?;
        Some("[".repeat(dimensions) + &bound)
    })
}

/// Whether two parameter lists erase alike. A parameter whose erasure
/// doesn't resolve is compared as written, and two that neither resolves nor
/// spells count as alike, so an unsure edit is refused.
pub(crate) fn same_erasure(
    mine: &[(Option<String>, TypeRef)],
    theirs: &[(Option<String>, TypeRef)],
) -> bool {
    mine.len() == theirs.len()
        && mine
            .iter()
            .zip(theirs)
            .all(|((a, a_ref), (b, b_ref))| match (a, b) {
                (Some(a), Some(b)) => a == b,
                _ => match (written_erasure(a_ref), written_erasure(b_ref)) {
                    (Some(a), Some(b)) => a == b,
                    _ => true,
                },
            })
}

/// The erasure of `ty` as the source spells it, without type arguments, for
/// a parameter whose type doesn't resolve; `None` for a form it can't spell.
fn written_erasure(ty: &TypeRef) -> Option<String> {
    match ty.unannotated() {
        TypeRef::Named {
            qualifier, name, ..
        } => Some(
            qualifier
                .iter()
                .chain(std::iter::once(name))
                .map(|segment| segment.as_str())
                .collect::<Vec<_>>()
                .join("."),
        ),
        TypeRef::Array { element, .. } => written_erasure(element).map(|e| e + "[]"),
        TypeRef::Primitive(primitive) => Some(format!("{primitive:?}")),
        _ => None,
    }
}

/// The erased descriptor of the type variable `name` that a parameter of
/// member `index` of `owner` is written with: its leftmost bound's, or
/// `Object` without one (JLS 4.6). `None` when neither the member nor its
/// class declares a type variable of that name, as for a type that
/// doesn't resolve.
pub(crate) fn type_variable_erasure(
    db: &dyn Db,
    owner: TypeId<'_>,
    index: u32,
    name: &str,
) -> Option<String> {
    let DeclOrigin::Source(file) = owner.origin(db) else {
        return None;
    };
    let source = db.lookup_file(file)?;
    let tree = vlie_def::queries::item_tree(db, source);
    let (own, class_params) =
        if let Some(class) = vlie_def::class_item_for_fqn(tree, &owner.fqn(db)) {
            let own = match class.members.get(index as usize) {
                Some(MemberItem::Method(f)) => &f.type_params[..],
                Some(MemberItem::Constructor(c)) => &c.type_params[..],
                _ => &[],
            };
            (own, &class.type_params[..])
        } else {
            let vlie_def::Item::Function(function) = tree.items.get(index as usize)? else {
                return None;
            };
            (&function.type_params[..], &[][..])
        };
    let variable = own
        .iter()
        .chain(class_params)
        .find(|p| p.name.as_str() == name)?;
    let mut out = String::new();
    match variable.bounds.first() {
        Some(bound) => descriptor(db, owner, bound, &mut out),
        None => out.push_str("Ljava/lang/Object;"),
    }
    Some(out)
}

/// Append the JVM field descriptor of `ty`, as it reads in `owner`'s scope.
pub(crate) fn descriptor(db: &dyn Db, owner: TypeId<'_>, ty: &TypeRef, out: &mut String) {
    descriptor_inner(db, owner, ty, false, out);
}

fn descriptor_inner(db: &dyn Db, owner: TypeId<'_>, ty: &TypeRef, boxed: bool, out: &mut String) {
    match ty {
        TypeRef::Primitive(p) => {
            if boxed {
                out.push_str("Ljava/lang/");
                out.push_str(primitive_box(*p));
                out.push(';');
            } else {
                out.push(primitive_letter(*p));
            }
        }
        TypeRef::Array { element, .. } => {
            out.push('[');
            descriptor_inner(db, owner, element, false, out);
        }
        // A class file's type variable, which a `Named` one below also
        // writes as `Object` when nothing resolves it.
        TypeRef::TypeVariable { .. } => out.push_str("Ljava/lang/Object;"),
        TypeRef::Named {
            type_args,
            nullable,
            ..
        } => {
            let resolved = resolve_in(db, owner, ty);
            let Some(tid) = resolved else {
                // A type variable, or a name nothing resolves.
                out.push_str("Ljava/lang/Object;");
                return;
            };
            let fqn = tid.fqn(db);
            // A Kotlin primitive compiles to the JVM primitive, or to its
            // box when nullable or inside `kotlin.Array<T>`. Reading the
            // resolved FQN also covers Kotlin typealiases to primitives and arrays.
            if fqn.package == "kotlin"
                && let [simple] = fqn.class_path.as_ref()
            {
                if let Some((letter, boxed_name)) = kotlin_primitive(simple.as_str()) {
                    if !boxed && *nullable == vlie_types::Nullability::NotNull {
                        out.push(letter);
                    } else {
                        out.push_str("Ljava/lang/");
                        out.push_str(boxed_name);
                        out.push(';');
                    }
                    return;
                }
                if let Some((letter, _)) = simple
                    .as_str()
                    .strip_suffix("Array")
                    .and_then(kotlin_primitive)
                {
                    out.push('[');
                    out.push(letter);
                    return;
                }
                if simple.as_str() == "Array" {
                    out.push('[');
                    match type_args.first().map(TypeRef::unannotated) {
                        Some(TypeRef::Wildcard {
                            bound: Some((vlie_def::WildcardBound::Extends, inner)),
                        }) => descriptor_inner(db, owner, inner, true, out),
                        Some(TypeRef::Wildcard { .. }) | None => {
                            out.push_str("Ljava/lang/Object;");
                        }
                        Some(inner) => descriptor_inner(db, owner, inner, true, out),
                    }
                    return;
                }
            }
            out.push('L');
            out.push_str(&binary_name(db, tid));
            out.push(';');
        }
        TypeRef::Function {
            context,
            receiver,
            params,
            suspend,
            ..
        } => {
            let arity = context.len()
                + usize::from(receiver.is_some())
                + params.len()
                + usize::from(*suspend);
            let _ = write!(out, "Lkotlin/jvm/functions/Function{arity};");
        }
        // A type annotation and `T & Any` leave the erased descriptor alone.
        TypeRef::Annotated { inner, .. } | TypeRef::DefinitelyNonNull(inner) => {
            descriptor_inner(db, owner, inner, boxed, out);
        }
        TypeRef::Wildcard { .. } | TypeRef::Intersection(_) | TypeRef::Error => {
            out.push_str("Ljava/lang/Object;");
        }
    }
}

/// The type `ty` names in `owner`'s scope.
pub(crate) fn resolve_in<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    let (DeclOrigin::Source(file)
    | DeclOrigin::Anonymous { file, .. }
    | DeclOrigin::Local { file, .. }) = owner.origin(db)
    else {
        // A class file names its types fully qualified.
        let TypeRef::Named {
            qualifier, name, ..
        } = ty.unannotated()
        else {
            return None;
        };
        let package: Vec<&str> = qualifier.iter().map(|n| n.as_str()).collect();
        return vlie_def::resolve_type_id(db, &package.join("."), name.as_str());
    };
    let source = db.lookup_file(file)?;
    let imports = vlie_resolve::file_import_map(db, source);
    let enclosing = crate::hierarchy::body_class_target(db, owner)
        .and_then(|target| {
            let root = vlie_parser::queries::full_cst(db, source).cst();
            vlie_parser::positioning::token_at_offset(&root, target.full_range.start())
                .right_biased()
        })
        .map(|token| crate::navigation::enclosing_class_path(&token))
        .unwrap_or_else(|| owner.fqn(db).class_path.to_vec());
    vlie_resolve::resolve_type_ref_to_id_in_class_scope(db, &imports, ty, &enclosing)
}

pub(crate) fn primitive_letter(p: PrimitiveType) -> char {
    match p {
        PrimitiveType::Boolean => 'Z',
        PrimitiveType::Byte => 'B',
        PrimitiveType::Short => 'S',
        PrimitiveType::Int => 'I',
        PrimitiveType::Long => 'J',
        PrimitiveType::Float => 'F',
        PrimitiveType::Double => 'D',
        PrimitiveType::Char => 'C',
        PrimitiveType::Void => 'V',
    }
}

fn primitive_box(p: PrimitiveType) -> &'static str {
    match p {
        PrimitiveType::Boolean => "Boolean",
        PrimitiveType::Byte => "Byte",
        PrimitiveType::Short => "Short",
        PrimitiveType::Int => "Integer",
        PrimitiveType::Long => "Long",
        PrimitiveType::Float => "Float",
        PrimitiveType::Double => "Double",
        PrimitiveType::Char => "Character",
        PrimitiveType::Void => "Void",
    }
}

/// A Kotlin primitive's JVM descriptor letter and its box in `java.lang`.
pub(crate) fn kotlin_primitive(name: &str) -> Option<(char, &'static str)> {
    Some(match name {
        "Boolean" => ('Z', "Boolean"),
        "Byte" => ('B', "Byte"),
        "Short" => ('S', "Short"),
        "Int" => ('I', "Integer"),
        "Long" => ('J', "Long"),
        "Float" => ('F', "Float"),
        "Double" => ('D', "Double"),
        "Char" => ('C', "Character"),
        _ => return None,
    })
}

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
                    class Box {\n\
                      fun take(a: IntArray, b: Array<Int>, c: Num, d: Num?, f: (Int) -> Int, s: suspend (Int) -> Int) {}\n\
                    }";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let found = moniker(db.db(), file, at(text, "take", 0)).unwrap();
        assert_eq!(
            found.identifier,
            "k/Box#take([I[Ljava/lang/Integer;ILjava/lang/Integer;Lkotlin/jvm/functions/Function1;Lkotlin/jvm/functions/Function2;)"
        );
    }
}
