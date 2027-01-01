// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The methods a Java class gains from a delegate field, Lombok's
//! `@Delegate` (ADR-0687, ADR-0688).
//!
//! A processor plugin states a `delegate` fact about a class: a field, the
//! types whose methods the class gains, the field's own type when it names
//! none, and the types whose methods it doesn't. This module resolves the
//! fact in the class's file and answers which methods the class gains:
//! every public instance method of the delegated types and their
//! supertypes, `Object`'s left out, less each whose name and parameter
//! erasures, read with the delegated type's arguments, match a method an
//! excluded type declares or inherits (REQ-1474). Method lookup and J13008
//! read the same answer, so a call and the abstract-method check agree
//! (REQ-1495).

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_extension_declarations::extensions::{ClassFact, java_declarations};
use vlie_item_tree::{Name, Visibility};
use vlie_salsa::{Db, FileId, TypeId};
use vlie_type_model::{Type, TypeArg, TypeKind};

/// A method a class gains from a delegate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DelegatedMethod<'db> {
    /// The type that declares it.
    pub owner: TypeId<'db>,
    /// Its member index in `owner`.
    pub index: u32,
    pub name: Name,
    /// The erasures of its parameter types read with the delegated type's
    /// arguments, `List<String>`'s `add(E)` as `[String]`.
    pub erasures: Box<[String]>,
}

/// The type a type argument stands for in an erasure: a wildcard's bound,
/// or `Object`'s erasure for an unbounded or lower-bounded one.
fn argument_type<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    arg: &TypeArg<'db>,
) -> Option<Type<'db>> {
    match arg {
        TypeArg::Invariant(t) | TypeArg::Covariant(t) => Some(*t),
        TypeArg::Contravariant(_) | TypeArg::Star => {
            let object =
                vlie_declaration_index::resolve_type_id_in_view(db, view, "java.lang", "Object")?;
            Some(Type::new(
                db,
                TypeKind::Applied {
                    base: object,
                    args: Box::default(),
                    outer: None,
                },
                vlie_type_model::Nullability::NotNull,
            ))
        }
    }
}

/// The public instance methods of `ty`'s class and its supertypes, `Object`'s
/// left out, each with its parameters' erasures read with `ty`'s arguments.
fn methods_of<'db>(db: &'db dyn Db, from: FileId, ty: Type<'db>) -> Vec<DelegatedMethod<'db>> {
    let TypeKind::Applied { base, args, .. } = ty.kind(db) else {
        return Vec::new();
    };
    let base = *base;
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
    let is_raw = vlie_type_hierarchy::supertypes::is_raw_class_type(db, view, ty);
    let args: Option<Vec<Type<'db>>> = if is_raw {
        None
    } else {
        args.iter().map(|a| argument_type(db, view, a)).collect()
    };
    let object = vlie_declaration_index::resolve_type_id_in_view(db, view, "java.lang", "Object");
    let Some(set) = crate::abstract_members::closure_members(db, from, base) else {
        return Vec::new();
    };
    let mut reach_cache: FxHashMap<TypeId<'db>, Option<Vec<Type<'db>>>> = FxHashMap::default();
    let mut seen: FxHashMap<Name, FxHashSet<Box<[String]>>> = FxHashMap::default();
    let mut out: Vec<DelegatedMethod<'db>> = Vec::new();
    for m in &set.methods {
        if m.is_static || m.visibility != Visibility::Public || Some(m.owner) == object {
            continue;
        }
        // The arguments `base` gives the owner, written with `base`'s type
        // variables, which take the delegated type's arguments. A raw delegate
        // erases all supertypes (JLS 4.8).
        let owner_args = if is_raw {
            None
        } else {
            reach_cache
                .entry(m.owner)
                .or_insert_with(|| {
                    match vlie_type_relations::override_return::owner_reach(db, view, base, m.owner) {
                        Some(Some(reach)) => match &args {
                            Some(given) if !given.is_empty() => Some(
                                reach
                                    .iter()
                                    .map(|t| {
                                        vlie_type_hierarchy::type_resolve::substitute_owner_type_params(
                                            db, base, *t, given, None,
                                        )
                                    })
                                    .collect(),
                            ),
                            _ => Some(reach),
                        },
                        _ => None,
                    }
                })
                .as_deref()
        };
        let Some(erasures) = vlie_type_relations::member_parameters::erased_parameter_names_given(
            db, view, m.owner, m.index, owner_args,
        ) else {
            continue;
        };
        // An override reads the same: the first, the lowest, stands.
        if seen
            .get(&m.name)
            .is_some_and(|sigs| sigs.contains(erasures.as_ref()))
        {
            continue;
        }
        seen.entry(m.name.clone())
            .or_default()
            .insert(erasures.clone());
        out.push(DelegatedMethod {
            owner: m.owner,
            index: m.index,
            name: m.name.clone(),
            erasures,
        });
    }
    out
}

/// The methods `class` gains from its delegate fields, read by the
/// compilation of `from` (REQ-1474, REQ-1495). Empty for a class no plugin
/// states a delegate about.
pub fn delegated_methods<'db>(
    db: &'db dyn Db,
    from: FileId,
    class: TypeId<'db>,
) -> Vec<DelegatedMethod<'db>> {
    delegates(db, from, class)
        .into_iter()
        .flat_map(|d| d.methods)
        .collect()
}

/// A delegate of a class: the type a call is looked up on, and the methods
/// of it the class gains.
pub struct Delegate<'db> {
    pub ty: Type<'db>,
    pub methods: Vec<DelegatedMethod<'db>>,
}

impl<'db> Delegate<'db> {
    /// The methods named `name` of the delegate's type and its supertypes
    /// the class doesn't gain, which a lookup of a call on the delegate's
    /// type leaves out.
    pub fn hidden(
        &self,
        db: &'db dyn Db,
        from: FileId,
        name: &str,
    ) -> FxHashSet<(TypeId<'db>, u32)> {
        let TypeKind::Applied { base, .. } = self.ty.kind(db) else {
            return FxHashSet::default();
        };
        let Some(set) = crate::abstract_members::closure_members(db, from, *base) else {
            return FxHashSet::default();
        };
        let kept: FxHashSet<(TypeId<'db>, u32)> = self
            .methods
            .iter()
            .filter(|d| d.name.as_str() == name)
            .map(|d| (d.owner, d.index))
            .collect();
        set.methods
            .iter()
            .filter(|m| m.name.as_str() == name && !kept.contains(&(m.owner, m.index)))
            .map(|m| (m.owner, m.index))
            .collect()
    }
}

/// Each delegate of `class`, with the methods it gives the class, a method
/// an earlier delegate gives already left out.
pub fn delegates<'db>(db: &'db dyn Db, from: FileId, class: TypeId<'db>) -> Vec<Delegate<'db>> {
    let Some(location) = vlie_declaration_index::type_decl(db, class).source_location(db) else {
        return Vec::new();
    };
    let Some(file) = db.lookup_file(location.file) else {
        return Vec::new();
    };
    if file.language(db) != vlie_salsa::Language::Java {
        return Vec::new();
    }
    let decls = java_declarations(db, file);
    let delegates: Vec<_> = decls
        .facts()
        .iter()
        .filter(|f| f.class_id == location.ast_id)
        .filter_map(|f| match &f.fact {
            ClassFact::Delegate {
                field_slot,
                types,
                excludes,
            } => Some((&f.class, *field_slot, types, excludes)),
            _ => None,
        })
        .collect();
    if delegates.is_empty() {
        return Vec::new();
    }
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
    let fim = vlie_name_resolution::file_import_map(db, file);
    let resolve = |tr: &vlie_item_tree::TypeRef| {
        let ty = vlie_type_hierarchy::type_resolve::resolve_type_ref_with_owner(
            db,
            &fim,
            tr,
            Some(class),
        );
        vlie_type_views::platform_reading::canonicalize_type_in_view(db, view, ty)
    };
    let mut given: FxHashMap<Name, FxHashSet<Box<[String]>>> = FxHashMap::default();
    let mut out: Vec<Delegate<'db>> = Vec::new();
    for (loc, field_slot, types, excludes) in delegates {
        let delegated: Vec<Type<'db>> = if types.is_empty() {
            let field = vlie_declaration_index::navigate_class_item(&decls.tree, loc)
                .and_then(|c| c.members.get(field_slot as usize));
            match field {
                Some(vlie_item_tree::MemberItem::Field(f)) => vec![resolve(&f.type_ref)],
                _ => Vec::new(),
            }
        } else {
            types.iter().map(resolve).collect()
        };
        let mut excluded: FxHashMap<Name, FxHashSet<Box<[String]>>> = FxHashMap::default();
        for tr in excludes {
            for m in methods_of(db, from, resolve(tr)) {
                excluded.entry(m.name).or_default().insert(m.erasures);
            }
        }
        for ty in delegated {
            let mut methods = Vec::new();
            for m in methods_of(db, from, ty) {
                let is_excluded = excluded
                    .get(&m.name)
                    .is_some_and(|sigs| sigs.contains(m.erasures.as_ref()));
                let already_given = given
                    .get(&m.name)
                    .is_some_and(|sigs| sigs.contains(m.erasures.as_ref()));
                if is_excluded || already_given {
                    continue;
                }
                given
                    .entry(m.name.clone())
                    .or_default()
                    .insert(m.erasures.clone());
                methods.push(m);
            }
            out.push(Delegate { ty, methods });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
    use vlie_salsa::TestDb;
    use vlie_type_model::Nullability;

    use super::*;

    #[test]
    fn methods_of_erases_raw_delegate_and_substitutes_parameterized_and_wildcard_args() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public class String {}");
        let (_, file) = db.add_java(
            "public class Box<T> {\n\
                 public void put(T item) {}\n\
             }\n",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, file);
        let box_id = resolve_type_id_in_view(db, view, "", "Box").expect("Box");
        let string_ty = Type::new(
            db,
            TypeKind::Applied {
                base: resolve_type_id_in_view(db, view, "java.lang", "String").expect("String"),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let mk_box = |args: Box<[_]>| {
            Type::new(
                db,
                TypeKind::Applied {
                    base: box_id,
                    args,
                    outer: None,
                },
                Nullability::NotNull,
            )
        };
        let put_erasure = |ty| {
            methods_of(db, file, ty)
                .into_iter()
                .find(|m| m.name.as_str() == "put")
                .expect("put method")
                .erasures
        };

        assert_eq!(
            put_erasure(mk_box(Box::new([TypeArg::Invariant(string_ty)]))).as_ref(),
            &["java.lang.String".to_owned()]
        );
        assert_eq!(
            put_erasure(mk_box(Box::new([]))).as_ref(),
            &["java.lang.Object".to_owned()],
            "raw delegate must erase supertype type arguments"
        );
        assert_eq!(
            put_erasure(mk_box(Box::new([TypeArg::Star]))).as_ref(),
            &["java.lang.Object".to_owned()]
        );
        assert_eq!(
            put_erasure(mk_box(Box::new([TypeArg::Covariant(string_ty)]))).as_ref(),
            &["java.lang.String".to_owned()]
        );
    }
}
