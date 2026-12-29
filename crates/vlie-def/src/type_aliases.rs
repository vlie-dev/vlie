// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Kotlin typealiases of a package and of a class, those the workspace's
//! source declares and those a library's metadata records. An alias is no
//! class, so no type index holds one.

mod enclosing;
mod expand;
mod expanded;
mod identity;
mod library;
mod lookup;
mod subst;
mod type_ref;

pub use expanded::{
    AliasError, ExpandedAlias, ExpandedAliasType, ExpandedFunctionType, ExpandedTypeArg,
    MAX_ALIAS_EXPANSION_DEPTH, MAX_ALIAS_EXPANSION_NODES, MAX_TYPE_REF_NODES,
};
pub use identity::{source_alias_at, source_alias_item, type_alias_name};
pub use lookup::{ClassifierLookup, ClassifierScope, lookup_kotlin_classifier};

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_salsa::{Db, FileId, TypeId};
use vlie_types::Nullability;

use crate::decl_provider::declared_kotlin_type;
use crate::decl_queries::{
    ClassViewKey, classpath_facades, enclosing_class_type_id, type_decl_in,
};
use crate::item_tree::{Item, MemberItem, Name, TypeAliasItem, TypeRef, Visibility};
use crate::queries::item_tree;
use crate::source_callables::source_package_aliases;

/// The declaration of one typealias.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub enum TypeAliasLoc<'db> {
    /// A source file's top-level item.
    Source {
        /// The declaring file.
        file: FileId,
        /// The alias's index among the file's top-level items.
        item_index: u32,
    },
    /// A member of a source class.
    Member {
        /// The declaring class.
        owner: TypeId<'db>,
        /// The alias's index among the class's members.
        index: u32,
    },
    /// An alias in the metadata of a library's file facade or class.
    Library {
        /// The facade or the class.
        facade: TypeId<'db>,
        /// The alias's index in the metadata.
        index: u32,
    },
}

/// What a typealias declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeAliasDecl {
    /// The names of its type parameters.
    pub type_params: Box<[Name]>,
    /// The type it stands for: a source alias's as written, resolved
    /// through its file's imports, and a library alias's with every name
    /// qualified and every nested alias expanded.
    pub aliased: TypeRef,
    pub visibility: Visibility,
}

impl TypeAliasDecl {
    fn of_source(alias: &TypeAliasItem) -> Self {
        Self {
            type_params: alias.type_params.iter().map(|p| p.name.clone()).collect(),
            aliased: alias.aliased_type.clone(),
            visibility: alias.visibility,
        }
    }
}

/// The typealiases of the Kotlin file facades `package` holds on the
/// classpath, sorted by name.
#[salsa::tracked(returns(ref))]
fn classpath_type_aliases<'db>(
    db: &'db dyn Db,
    package: vlie_salsa::Name<'db>,
    view: ClassViewKey<'db>,
) -> Box<[(Box<str>, TypeId<'db>, u32)]> {
    let mut aliases = Vec::new();
    for facade in classpath_facades(db, package, view) {
        for (index, alias) in type_decl_in(db, view, facade)
            .kotlin_type_aliases()
            .iter()
            .enumerate()
        {
            aliases.push((Box::<str>::from(alias.name.as_str()), facade, index as u32));
        }
    }
    aliases.sort_by(|a, b| a.0.cmp(&b.0));
    aliases.into_boxed_slice()
}

/// The top-level typealias `name` of `package` as the file `from` sees it:
/// one its compilation sees in source, or one of the classpath. A private
/// alias is found in its own file alone.
pub fn package_type_alias<'db>(
    db: &'db dyn Db,
    from: FileId,
    package: &str,
    name: &str,
) -> Option<TypeAliasLoc<'db>> {
    let source = source_package_aliases(db, package, name)
        .find(|alias| alias.file == from)
        .or_else(|| {
            source_package_aliases(db, package, name).find(|alias| {
                alias.visibility != Visibility::Private
                    && crate::compilation_sees(db, from, alias.file)
            })
        });
    if let Some(alias) = source {
        return Some(alias.loc());
    }
    let aliases = classpath_type_aliases(
        db,
        vlie_salsa::Name::new(db, SmolStr::new(package)),
        ClassViewKey::of_file(db, from),
    );
    let at = aliases.partition_point(|(alias, ..)| &**alias < name);
    let (alias, facade, index) = aliases.get(at)?;
    (&**alias == name).then_some(TypeAliasLoc::Library {
        facade: *facade,
        index: *index,
    })
}

/// The item of the source typealias at `item_index` of `file`.
pub fn source_type_alias(db: &dyn Db, file: FileId, item_index: u32) -> Option<&TypeAliasItem> {
    match item_tree(db, db.lookup_file(file)?)
        .items
        .get(item_index as usize)?
    {
        Item::TypeAlias(alias) => Some(alias),
        _ => None,
    }
}

/// What the typealias `loc` declares, a library's read as the file `from`
/// reads it.
pub fn type_alias_decl<'db>(
    db: &'db dyn Db,
    from: FileId,
    loc: TypeAliasLoc<'db>,
) -> Option<TypeAliasDecl> {
    match loc {
        TypeAliasLoc::Source { file, item_index } => {
            source_type_alias(db, file, item_index).map(TypeAliasDecl::of_source)
        }
        TypeAliasLoc::Member { owner, index } => {
            match source_class_members(db, owner)?.get(index as usize)? {
                MemberItem::TypeAlias(alias) => Some(TypeAliasDecl::of_source(alias)),
                _ => None,
            }
        }
        TypeAliasLoc::Library { facade, index } => {
            let decl = type_decl_in(db, ClassViewKey::of_file(db, from), facade);
            let alias = decl.kotlin_type_aliases().get(index as usize)?;
            Some(TypeAliasDecl {
                type_params: alias
                    .type_parameters
                    .iter()
                    .map(|p| Name::new(p.name.clone()))
                    .collect(),
                aliased: alias
                    .expanded_type
                    .as_ref()
                    .or(alias.underlying_type.as_ref())
                    .map_or(TypeRef::Error, declared_kotlin_type),
                visibility: Visibility::Public,
            })
        }
    }
}

/// The members of the source class `owner`.
fn source_class_members<'db>(db: &'db dyn Db, owner: TypeId<'db>) -> Option<&'db [MemberItem]> {
    let vlie_salsa::DeclOrigin::Source(file) = owner.origin(db) else {
        return None;
    };
    let tree = crate::extensions::source_declarations(db, db.lookup_file(file)?);
    let loc = crate::locate_class_path(tree, &owner.fqn(db).class_path)?;
    Some(&crate::decl_provider::navigate_class_item(tree, &loc)?.members)
}

/// The typealias `name` that the class `owner` itself declares, as the
/// compilation `view` reads a library class.
pub fn declared_type_alias<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
) -> Option<TypeAliasLoc<'db>> {
    if owner.origin(db) == vlie_salsa::DeclOrigin::Bytecode {
        let index = type_decl_in(db, view, owner)
            .kotlin_type_aliases()
            .iter()
            .position(|alias| alias.name.as_str() == name)?;
        return Some(TypeAliasLoc::Library {
            facade: owner,
            index: index as u32,
        });
    }
    let index = source_class_members(db, owner)?.iter().position(
        |member| matches!(member, MemberItem::TypeAlias(alias) if alias.name.as_str() == name),
    )?;
    Some(TypeAliasLoc::Member {
        owner,
        index: index as u32,
    })
}

/// The typealias `ty` names in the Kotlin file `file`, outside any class of
/// it: a simple name through the file's scopes, or a qualified name, after a
/// package or after the class that declares the alias.
pub fn type_alias_named<'db>(
    db: &'db dyn Db,
    file: FileId,
    ty: &TypeRef,
) -> Option<TypeAliasLoc<'db>> {
    let TypeRef::Named {
        qualifier, name, ..
    } = ty.unannotated()
    else {
        return None;
    };
    let scope = ClassifierScope {
        file,
        enclosing: &[],
        type_params: &[],
    };
    lookup_kotlin_classifier(db, scope, qualifier, name).as_alias()
}

/// The typealias `ty` names in the Kotlin file `file` through one of the
/// `enclosing` classes, innermost first: one a class's own code sees by its
/// simple name, or a class's in scope there, as `Nested.Alias` names it.
pub fn enclosing_type_alias_named<'db>(
    db: &'db dyn Db,
    file: FileId,
    enclosing: &[TypeId<'db>],
    ty: &TypeRef,
) -> Option<TypeAliasLoc<'db>> {
    let TypeRef::Named {
        qualifier, name, ..
    } = ty.unannotated()
    else {
        return None;
    };
    if enclosing.is_empty() || !db.lookup_file(file)?.language(db).is_kotlin() {
        return None;
    }
    if qualifier.is_empty() {
        return lookup::lookup_enclosing_simple(db, file, enclosing, name.as_str()).as_alias();
    }
    let scope = ClassifierScope {
        file,
        enclosing,
        type_params: &[],
    };
    let alias = lookup_kotlin_classifier(db, scope, qualifier, name).as_alias()?;
    // A package-qualified top-level alias (`pkg.Alias`) belongs to file scope
    // rather than an enclosing class; only class-declared member aliases
    // (`Outer.Alias`) resolve through `enclosing_type_alias_named`.
    let view = ClassViewKey::of_file(db, file);
    match alias {
        TypeAliasLoc::Member { .. } => Some(alias),
        TypeAliasLoc::Library { facade, .. }
            if !type_decl_in(db, view, facade).is_kotlin_file_facade(db) =>
        {
            Some(alias)
        }
        TypeAliasLoc::Source { .. } | TypeAliasLoc::Library { .. } => None,
    }
}

/// The alias named in a Kotlin type reference, through class and file scopes.
pub fn type_alias_in_scope<'db>(
    db: &'db dyn Db,
    file: FileId,
    enclosing: &[TypeId<'db>],
    ty: &TypeRef,
) -> Option<TypeAliasLoc<'db>> {
    let TypeRef::Named {
        qualifier, name, ..
    } = ty.unannotated()
    else {
        return None;
    };
    let scope = ClassifierScope {
        file,
        enclosing,
        type_params: &[],
    };
    lookup_kotlin_classifier(db, scope, qualifier, name).as_alias()
}

/// `class` and the classes around it, innermost first.
pub fn class_and_enclosing<'db>(db: &'db dyn Db, class: TypeId<'db>) -> Vec<TypeId<'db>> {
    std::iter::successors(Some(class), |&class| enclosing_class_type_id(db, class)).collect()
}

/// The type `ty` stands for when it names a typealias in the Kotlin file
/// `file`, outside any class of it: the alias's own type with the alias's
/// type parameters replaced by `ty`'s arguments, every alias in it expanded
/// and every class in it named by its qualified name, so any file can
/// resolve it. `None` when `ty` names no alias.
pub fn expand_type_alias(db: &dyn Db, file: FileId, ty: &TypeRef) -> Option<TypeRef> {
    let loc = type_alias_named(db, file, ty)?;
    expand(db, file, loc, ty)
}

/// [`expand_type_alias`] for a type that names a typealias through one of
/// the `enclosing` classes, innermost first
/// ([`enclosing_type_alias_named`]).
pub fn expand_enclosing_type_alias<'db>(
    db: &'db dyn Db,
    file: FileId,
    enclosing: &[TypeId<'db>],
    ty: &TypeRef,
) -> Option<TypeRef> {
    let loc = enclosing_type_alias_named(db, file, enclosing, ty)?;
    expand(db, file, loc, ty)
}

/// Expand `ty` using the already-resolved typealias declaration `loc` in
/// `file`, replacing the alias's type parameters with `ty`'s type arguments
/// and propagating nullability.
pub fn expand_type_alias_loc<'db>(
    db: &'db dyn Db,
    file: FileId,
    loc: TypeAliasLoc<'db>,
    ty: &TypeRef,
) -> Option<TypeRef> {
    expand(db, file, loc, ty)
}

fn expand<'db>(
    db: &'db dyn Db,
    file: FileId,
    loc: TypeAliasLoc<'db>,
    ty: &TypeRef,
) -> Option<TypeRef> {
    let TypeRef::Named {
        type_args,
        nullable,
        ..
    } = ty.unannotated()
    else {
        return None;
    };
    let (type_params, aliased) = aliased_with_params(db, file, loc)?;
    let expanded = aliased.map_named(&mut |named| match named {
        TypeRef::Named {
            qualifier,
            name,
            nullable,
            ..
        } if qualifier.is_empty() => {
            let index = type_params.iter().position(|p| p == name)?;
            let arg = type_args.get(index).cloned().unwrap_or(TypeRef::Error);
            Some(arg.or_nullable(*nullable))
        }
        _ => None,
    });
    Some(expanded.or_nullable(*nullable))
}

/// The resolved declaration of the typealias `loc` (its type parameters and
/// expanded right-hand side retaining resolved class and enclosing identities),
/// read in `from`'s view for library aliases and in the declaring scope for
/// source and member aliases.
pub fn expanded_alias_decl<'db>(
    db: &'db dyn Db,
    from: FileId,
    loc: TypeAliasLoc<'db>,
) -> Option<ExpandedAlias<'db>> {
    match loc {
        TypeAliasLoc::Source { file, item_index } => {
            let item = source_type_alias(db, file, item_index)?;
            let type_params: Arc<[Name]> =
                item.type_params.iter().map(|p| p.name.clone()).collect();
            let body = Arc::clone(
                &expand::source_alias_expansion(db, db.lookup_file(file)?, loc).body,
            );
            Some(ExpandedAlias { type_params, body })
        }
        TypeAliasLoc::Member { owner, index } => {
            let vlie_salsa::DeclOrigin::Source(file) = owner.origin(db) else {
                return None;
            };
            let MemberItem::TypeAlias(item) =
                source_class_members(db, owner)?.get(index as usize)?
            else {
                return None;
            };
            let type_params: Arc<[Name]> =
                item.type_params.iter().map(|p| p.name.clone()).collect();
            let body = Arc::clone(
                &expand::source_alias_expansion(db, db.lookup_file(file)?, loc).body,
            );
            Some(ExpandedAlias { type_params, body })
        }
        TypeAliasLoc::Library { facade, index } => {
            let view = ClassViewKey::of_file(db, from);
            library::lower_library_alias(db, view, from, facade, index)
        }
    }
}

/// Expand the typealias `loc` with already-resolved `type_args` and
/// `use_nullability`, returning the resolved [`ExpandedAliasType`].
pub fn expand_type_alias_loc_resolved<'db>(
    db: &'db dyn Db,
    from: FileId,
    loc: TypeAliasLoc<'db>,
    type_args: &[ExpandedTypeArg<'db>],
    use_nullability: Nullability,
) -> Option<Arc<ExpandedAliasType<'db>>> {
    let decl = expanded_alias_decl(db, from, loc)?;
    Some(decl.body.substitute(type_args, use_nullability))
}

/// The type the typealias `loc` stands for, projected to a [`TypeRef`] with its
/// own type parameters left as names, every alias in it expanded, and every
/// class in it qualified (preserving enclosing type arguments in
/// `qualifier_args`).
pub fn aliased_type<'db>(db: &'db dyn Db, from: FileId, loc: TypeAliasLoc<'db>) -> Option<TypeRef> {
    aliased_with_params(db, from, loc).map(|(_, aliased)| aliased)
}

/// The expanded RHS projected to [`TypeRef`] and the parameters still named in
/// it.
pub fn aliased_with_params<'db>(
    db: &'db dyn Db,
    from: FileId,
    loc: TypeAliasLoc<'db>,
) -> Option<(Box<[Name]>, TypeRef)> {
    let expanded = expanded_alias_decl(db, from, loc)?;
    let params: Box<[Name]> = expanded.type_params.iter().cloned().collect();
    Some((params, expanded.body.to_type_ref(db)))
}

fn dotted(path: &[Name]) -> SmolStr {
    let segments: Vec<&str> = path.iter().map(Name::as_str).collect();
    SmolStr::from(segments.join("."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item_tree::Nullability;
    use std::sync::Arc;
    use vlie_salsa::TestDb;

    /// A database whose classpath is the Kotlin standard library, `None` when
    /// none is installed.
    fn with_stdlib(source: &str) -> Option<(TestDb, FileId)> {
        let Some(path) = vlie_stubs::detect_kotlin_stdlib() else {
            vlie_common::testing::lacks("the Kotlin standard library jar", false);
            return None;
        };
        let mut db = TestDb::new();
        let jars: Arc<[vlie_salsa::JarEntry]> =
            Arc::from([vlie_salsa::JarEntry::new(path, [0; 16])].as_slice());
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(classpath);
        let file = db.add_kotlin(source).1;
        db.seal_workspace();
        Some((db, file))
    }

    /// A library's alias reads from its file facade's metadata: its type
    /// parameters, and the type it stands for with every name qualified.
    #[test]
    fn a_library_alias_reads_from_kotlin_metadata() {
        let Some((db, file)) = with_stdlib("package p\n") else {
            return;
        };
        let loc = package_type_alias(db.db(), file, "kotlin.collections", "ArrayList")
            .expect("`kotlin.collections.ArrayList` is a typealias of the stdlib");
        assert!(matches!(loc, TypeAliasLoc::Library { .. }));
        let decl = type_alias_decl(db.db(), file, loc).expect("the alias has a declaration");
        assert_eq!(&*decl.type_params, [Name::new("E")]);
        let TypeRef::Named {
            qualifier,
            name,
            type_args,
            ..
        } = &decl.aliased
        else {
            panic!("a named type: {:?}", decl.aliased);
        };
        assert_eq!(qualifier.as_ref(), [Name::new("java"), Name::new("util")]);
        assert_eq!(name.as_str(), "ArrayList");
        assert_eq!(type_args.len(), 1);
        assert!(package_type_alias(db.db(), file, "kotlin.collections", "NoSuchAlias").is_none());
    }

    /// A simple name the default imports bring in, and a qualified one,
    /// expand a library alias with the argument substituted and the
    /// nullability kept.
    #[test]
    fn a_library_alias_expands_with_its_arguments() {
        let Some((db, file)) = with_stdlib("package p\n") else {
            return;
        };
        let use_site = |qualifier: &[&str], nullable: Nullability| TypeRef::Named {
            qualifier: qualifier.iter().map(|s| Name::new(*s)).collect(),
            name: Name::new("ArrayList"),
            type_args: Box::new([TypeRef::named(Vec::new(), Name::new("String"))]),
            qualifier_args: Box::default(),
            nullable,
        };
        for qualifier in [&[][..], &["kotlin", "collections"][..]] {
            let expanded =
                expand_type_alias(db.db(), file, &use_site(qualifier, Nullability::Nullable))
                    .expect("a library alias expands");
            let TypeRef::Named {
                qualifier,
                name,
                type_args,
                nullable,
                ..
            } = &expanded
            else {
                panic!("a named type: {expanded:?}");
            };
            assert_eq!(qualifier.as_ref(), [Name::new("java"), Name::new("util")]);
            assert_eq!(name.as_str(), "ArrayList");
            assert!(
                matches!(&type_args[..], [TypeRef::Named { name, .. }] if name.as_str() == "String")
            );
            assert_eq!(*nullable, Nullability::Nullable);
        }
        // The resolved representation records `java.util.ArrayList<E>` directly.
        let loc = package_type_alias(db.db(), file, "kotlin.collections", "ArrayList")
            .expect("ArrayList alias");
        let resolved = expanded_alias_decl(db.db(), file, loc).expect("resolved library alias");
        assert_eq!(&*resolved.type_params, [Name::new("E")]);
        match resolved.body.as_ref() {
            ExpandedAliasType::Class {
                type_id,
                args,
                outer,
                nullable,
            } => {
                let fqn = type_id.fqn(db.db());
                assert_eq!(fqn.package.as_str(), "java.util");
                assert_eq!(fqn.class_path.as_ref(), ["ArrayList"]);
                assert!(outer.is_none());
                assert_eq!(*nullable, Nullability::NotNull);
                assert!(matches!(
                    args.as_ref(),
                    [ExpandedTypeArg::Invariant(arg)]
                        if matches!(arg.as_ref(), ExpandedAliasType::AliasParam { index: 0, name, .. } if name.as_str() == "E")
                ));
            }
            other => panic!("expected resolved Class, got {other:?}"),
        }
    }

    /// Library metadata `KotlinType::outer` lowers into `ExpandedAliasType::Class::outer`
    /// while preserving type arguments and parameter bindings across metadata versions.
    #[test]
    fn library_metadata_inner_class_alias_preserves_outer_type() {
        use vlie_stubs::kotlin_model::{
            KotlinClassifier, KotlinType, KotlinTypeParameter, KotlinTypeProjection,
            KotlinVariance,
        };

        let mut db = TestDb::new();
        let (_, file) = db.add_kotlin("package lib\nclass Outer<T> { inner class Inner<U> }\n");
        db.seal_workspace();

        let outer_id =
            crate::resolve_type_id_from(db.db(), file, "lib", "Outer").expect("lib.Outer");
        let view = ClassViewKey::of_file(db.db(), file);
        let inner_id =
            crate::declared_nested_type_id_in(db.db(), view, outer_id, "Inner").expect("Inner");

        let param_x = KotlinType {
            classifier: KotlinClassifier::TypeParameter {
                id: 0,
                name: SmolStr::new_static("X"),
            },
            ..KotlinType::class("")
        };
        let outer_kt = KotlinType {
            classifier: KotlinClassifier::Class(SmolStr::new_static("lib.Outer")),
            arguments: vec![KotlinTypeProjection::Type {
                variance: KotlinVariance::Invariant,
                ty: param_x,
            }],
            ..KotlinType::class("lib.Outer")
        };
        let inner_kt = KotlinType {
            classifier: KotlinClassifier::Class(SmolStr::new_static("lib.Outer$Inner")),
            arguments: vec![KotlinTypeProjection::Type {
                variance: KotlinVariance::Invariant,
                ty: KotlinType::class("kotlin.Int"),
            }],
            nullable: true,
            outer: Some(Box::new(outer_kt)),
            ..KotlinType::class("lib.Outer$Inner")
        };
        let alias_params = [KotlinTypeParameter {
            id: 0,
            name: SmolStr::new_static("X"),
            variance: KotlinVariance::Invariant,
            reified: false,
            upper_bounds: Vec::new(),
            annotations: Vec::new(),
        }];

        let lowered = library::lower_kotlin_type_for_test(
            db.db(),
            view,
            file,
            outer_id,
            &alias_params,
            &inner_kt,
        );
        match lowered.as_ref() {
            ExpandedAliasType::Class {
                type_id,
                args,
                outer,
                nullable,
            } => {
                assert_eq!(*type_id, inner_id);
                assert_eq!(*nullable, Nullability::Nullable);
                assert_eq!(args.len(), 1);
                let Some(outer_node) = outer else {
                    panic!("expected outer type on inner class");
                };
                match outer_node.as_ref() {
                    ExpandedAliasType::Class {
                        type_id: o_id,
                        args: o_args,
                        ..
                    } => {
                        assert_eq!(*o_id, outer_id);
                        assert!(matches!(
                            o_args.as_ref(),
                            [ExpandedTypeArg::Invariant(p)]
                                if matches!(p.as_ref(), ExpandedAliasType::AliasParam { index: 0, name, .. } if name.as_str() == "X")
                        ));
                    }
                    other => panic!("expected outer Class, got {other:?}"),
                }
            }
            other => panic!("expected inner Class, got {other:?}"),
        }

        // Projecting back to `TypeRef` preserves `qualifier_args` for `Outer<X>`.
        let projected = lowered.to_type_ref(db.db());
        let TypeRef::Named {
            qualifier,
            name,
            qualifier_args,
            nullable,
            ..
        } = projected
        else {
            panic!("expected Named projection, got {projected:?}");
        };
        assert_eq!(qualifier.as_ref(), [Name::new("lib"), Name::new("Outer")]);
        assert_eq!(name.as_str(), "Inner");
        assert_eq!(nullable, Nullability::Nullable);
        assert_eq!(qualifier_args.len(), 2);
        assert!(qualifier_args[0].is_empty());
        assert!(matches!(
            qualifier_args[1].as_ref(),
            [TypeRef::Named { name, .. }] if name.as_str() == "X"
        ));
    }
}
