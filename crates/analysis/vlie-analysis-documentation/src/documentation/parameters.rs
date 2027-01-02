// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The parameter types a KDoc link writes, as `String, Int` in
//! `[f(String, Int)]`, and the overload that takes them.

use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::MemberDeclKind;
use vlie_inference_bodies::{
    clash_parameters, parameter_erasure_name, resolve_type_ref_with_owner,
};
use vlie_item_tree::{Item, MemberItem, Modifiers, ParamItem, TypeRef};
use vlie_name_resolution::FileImportMap;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use vlie_analysis_symbols::navigation;

/// How a comment reads types: with its file's imports, in the view its file
/// reads declarations in.
#[derive(Clone, Copy)]
pub(super) struct Reading<'a, 'db> {
    pub(super) db: &'db dyn Db,
    pub(super) view: ClassViewKey<'db>,
    pub(super) imports: &'a FileImportMap<'db>,
}

/// A member of `class`, which `owner`, a supertype of it or the class
/// itself, declares at `index`.
#[derive(Clone, Copy)]
pub(super) struct Member<'db> {
    pub(super) class: TypeId<'db>,
    pub(super) owner: TypeId<'db>,
    pub(super) index: u32,
}

/// How well a declared parameter type fits a written one, the best first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    /// The same type.
    Same,
    /// A type of the same erasure, its nullability left out.
    Erasure,
    /// A type of the same simple name, where one of the two is a type
    /// variable or doesn't resolve.
    Name,
}

/// The types a link writes, in order.
pub(super) struct WrittenTypes<'db>(Vec<WrittenType<'db>>);

struct WrittenType<'db> {
    /// It without nullability, which `nullability` holds.
    ty: Type<'db>,
    nullability: Nullability,
    name: Option<String>,
    /// The names of its erasure, as a type without `null` and with it.
    erasures: [Option<String>; 2],
}

struct DeclaredType<'db> {
    /// It without nullability, which `nullability` holds, `Unknown` for one
    /// Java declares.
    ty: Type<'db>,
    nullability: Nullability,
    name: Option<String>,
    arity: Arity,
}

/// How many arguments a parameter takes, and for any number of them what its
/// declaration writes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Arity {
    One,
    /// Kotlin source, which writes the type of one: `vararg names: String`.
    ManyByElement,
    /// Java source and class files, which hold their array.
    ManyByArray,
}

impl Arity {
    /// That of a parameter of a source file with `modifiers`.
    fn of_source(modifiers: Modifiers, kotlin: bool) -> Self {
        match (modifiers.contains(Modifiers::VARARG), kotlin) {
            (false, _) => Self::One,
            (true, true) => Self::ManyByElement,
            (true, false) => Self::ManyByArray,
        }
    }

    /// Whether the type named `written` is the one declared as `declared`,
    /// its array or its element.
    fn takes(self, written: &str, declared: &str) -> bool {
        written == declared
            || match self {
                Self::One => false,
                Self::ManyByElement => written.strip_suffix("[]") == Some(declared),
                Self::ManyByArray => declared.strip_suffix("[]") == Some(written),
            }
    }
}

impl<'db> WrittenTypes<'db> {
    /// Reads `text`, what a link writes between its parentheses, in the
    /// scope of the class `around` the comment. `None` when a part of it is
    /// no type.
    pub(super) fn read(
        reading: Reading<'_, 'db>,
        around: Option<TypeId<'db>>,
        text: &str,
    ) -> Option<Self> {
        if text.trim().is_empty() {
            return Some(Self(Vec::new()));
        }
        let Reading { db, view, imports } = reading;
        let mut depth = 0usize;
        text.split(|c: char| {
            match c {
                '<' => depth += 1,
                '>' => depth = depth.saturating_sub(1),
                _ => {}
            }
            c == ',' && depth == 0
        })
        .map(|part| {
            let written = type_ref_of(part.trim())?;
            let ty = resolve_type_ref_with_owner(db, imports, &written, around);
            let erasure =
                |nullability| erasure_name(db, view, ty.with_top_nullability(db, nullability));
            Some(WrittenType {
                ty: ty.with_nullability_stripped(db),
                nullability: ty.nullability(db),
                name: simple_name(&written),
                erasures: [Nullability::NotNull, Nullability::Nullable].map(erasure),
            })
        })
        .collect::<Option<_>>()
        .map(Self)
    }

    /// The one of `members` that takes the written types best, the first of
    /// several that do.
    pub(super) fn best_of(
        &self,
        reading: Reading<'_, 'db>,
        members: impl Iterator<Item = Member<'db>>,
    ) -> Option<Member<'db>> {
        members
            .filter_map(|member| Some((self.fit(reading, member)?, member)))
            .min_by_key(|(fit, _)| *fit)
            .map(|(_, member)| member)
    }

    /// The worst fit of the parameters of `member`; `None` when it takes
    /// other types, or is no function or constructor.
    fn fit(&self, reading: Reading<'_, 'db>, member: Member<'db>) -> Option<Fit> {
        let declared = declared_types(reading, member)?;
        if declared.len() != self.0.len() {
            return None;
        }
        self.0
            .iter()
            .zip(&declared)
            .try_fold(Fit::Same, |worst, (written, declared)| {
                Some(worst.max(written.fit(reading, declared)?))
            })
    }
}

impl<'db> WrittenType<'db> {
    fn fit(&self, reading: Reading<'_, 'db>, declared: &DeclaredType<'db>) -> Option<Fit> {
        let Reading { db, view, .. } = reading;
        // One argument of any number of them isn't the parameter's type.
        let whole = declared.arity != Arity::ManyByElement;
        let as_null = declared.nullability == Nullability::Unknown
            || declared.nullability == self.nullability;
        if whole && as_null && self.ty == declared.ty && !self.ty.has_error(db) {
            return Some(Fit::Same);
        }
        let by_name = is_open(db, self.ty) || is_open(db, declared.ty);
        let (fit, name) = if by_name {
            (Fit::Name, declared.name.clone()?)
        } else {
            let declared = declared.ty.with_top_nullability(db, declared.nullability);
            (Fit::Erasure, erasure_name(db, view, declared)?)
        };
        let written = if by_name {
            std::slice::from_ref(&self.name)
        } else {
            &self.erasures
        };
        written
            .iter()
            .flatten()
            .any(|written| declared.arity.takes(written, &name))
            .then_some(fit)
    }
}

/// Whether only the name of `ty` can tell what it is.
fn is_open<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    ty.has_error(db) || matches!(ty.kind(db), TypeKind::TypeParam { .. })
}

/// The name of the erasure of `ty`, a Kotlin array by its element and `[]`.
fn erasure_name<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> Option<String> {
    let mut element = ty;
    let mut dimensions = String::new();
    while let TypeKind::Applied { base, args, .. } = element.kind(db)
        && let [TypeArg::Invariant(inner) | TypeArg::Covariant(inner)] = args[..]
        && is_array(db, *base)
    {
        // `Array<Int>` holds objects, as `IntArray` doesn't.
        element = inner.with_top_nullability(db, Nullability::Nullable);
        dimensions.push_str("[]");
    }
    Some(parameter_erasure_name(db, view, element)? + &dimensions)
}

/// Whether `class` is `kotlin.Array`.
fn is_array<'db>(db: &'db dyn Db, class: TypeId<'db>) -> bool {
    let fqn = class.fqn(db);
    fqn.package == "kotlin" && matches!(&fqn.class_path[..], [name] if name == "Array")
}

/// The type that the whole of `text` writes.
fn type_ref_of(text: &str) -> Option<TypeRef> {
    let parse = vlie_ast_kotlin::parse_kotlin_type(text);
    let root = SyntaxNode::new_root(parse.green().clone());
    let ty = root.children().next()?;
    (parse.errors().is_empty() && ty.text_range() == root.text_range())
        .then(|| vlie_item_tree::kotlin_type_ref(&ty))
}

/// The name of the class or the type variable `ty` writes, without its
/// package, `[]` after it for an array of one.
fn simple_name(ty: &TypeRef) -> Option<String> {
    match ty.unannotated() {
        TypeRef::Named {
            name, type_args, ..
        } => match (name.as_str(), &type_args[..]) {
            ("Array", [element]) => Some(simple_name(element)? + "[]"),
            (name, _) => Some(name.to_owned()),
        },
        TypeRef::TypeVariable { name, .. } => Some(name.to_string()),
        TypeRef::Array { element, .. } => Some(simple_name(element)? + "[]"),
        TypeRef::Wildcard {
            bound: Some((_, bound)),
        } => simple_name(bound),
        TypeRef::DefinitelyNonNull(inner) => simple_name(inner),
        _ => None,
    }
}

/// The value parameters of `member`, those of a Kotlin extension without
/// its receiver. `None` for a member that takes none of its own, as a
/// property does.
fn declared_types<'db>(
    reading: Reading<'_, 'db>,
    member: Member<'db>,
) -> Option<Vec<DeclaredType<'db>>> {
    let Reading { db, view, imports } = reading;
    let Member {
        class,
        owner,
        index,
    } = member;
    let decl = navigation::type_decl(db, view, owner);
    if decl.is_kotlin_file_facade(db)
        && let DeclOrigin::Source(file) = owner.origin(db)
    {
        let source = db.lookup_file(file)?;
        let tree = vlie_item_tree::queries::item_tree(db, source);
        let Item::Function(function) = tree.items.get(index as usize)? else {
            return None;
        };
        let imports = vlie_name_resolution::file_import_map(db, source);
        let declared = function.params.iter().map(|parameter| {
            let name = simple_name(&parameter.type_ref);
            let variable = function.type_params.iter().any(|p| {
                let element = name.as_deref().map(|name| name.trim_end_matches("[]"));
                element == Some(p.name.as_str())
            });
            let ty = if variable {
                Type::new_error(db)
            } else {
                resolve_type_ref_with_owner(db, &imports, &parameter.type_ref, None)
            };
            DeclaredType {
                ty: ty.with_nullability_stripped(db),
                nullability: ty.nullability(db),
                name,
                arity: Arity::of_source(parameter.modifiers, true),
            }
        });
        return Some(declared.collect());
    }
    let declaration = decl.member(db, index)?;
    let (MemberDeclKind::Method { .. } | MemberDeclKind::Constructor { .. }) = declaration.kind
    else {
        return None;
    };
    let written: Vec<(TypeRef, Arity)> = match source_parameters(db, owner, index) {
        Some((parameters, kotlin)) => parameters
            .iter()
            .map(|p| (p.type_ref.clone(), Arity::of_source(p.modifiers, kotlin)))
            .collect(),
        None => {
            let types = decl
                .kotlin_value_parameters(index)
                .unwrap_or_else(|| decl.member_param_type_refs(db, index).into_vec());
            let last = types.len().saturating_sub(1);
            let many = declaration.modifiers.contains(Modifiers::VARARG);
            types
                .into_iter()
                .enumerate()
                .map(|(at, ty)| {
                    let arity = if many && at == last {
                        Arity::ManyByArray
                    } else {
                        Arity::One
                    };
                    (ty, arity)
                })
                .collect()
        }
    };
    // A type that doesn't resolve keeps the others from being read only when
    // it is a bound, and then the names are left to compare.
    let types = clash_parameters(db, imports, class, owner, index)
        .map(|read| read.types)
        .filter(|types| types.len() == written.len())
        .unwrap_or_else(|| written.iter().map(|_| Type::new_error(db)).collect());
    Some(
        written
            .iter()
            .zip(types)
            .map(|((written, arity), ty)| DeclaredType {
                ty,
                nullability: match written.unannotated() {
                    TypeRef::Named { nullable, .. } => *nullable,
                    _ => Nullability::Unknown,
                },
                name: simple_name(written),
                arity: *arity,
            })
            .collect(),
    )
}

/// The parameters that the source of the class `owner` writes for its
/// member `index`, and whether that source is Kotlin.
fn source_parameters<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    index: u32,
) -> Option<(&'db [ParamItem], bool)> {
    let DeclOrigin::Source(file) = owner.origin(db) else {
        return None;
    };
    let source = db.lookup_file(file)?;
    let kotlin = source.language(db).is_kotlin();
    let tree = vlie_item_tree::queries::item_tree(db, source);
    let class = vlie_declaration_index::class_item_for_fqn(tree, &owner.fqn(db))?;
    match class.members.get(index as usize)? {
        MemberItem::Method(function) => Some((&function.params, kotlin)),
        MemberItem::Constructor(constructor) => Some((&constructor.params, kotlin)),
        _ => None,
    }
}
