// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Types, definitions and inference results as text that compares across
//! databases: a file prints as its path, never as its `FileId`.

use vlie_salsa::{Db, FqName, TypeId};
use vlie_test_mocks::TestDb;

/// Preserve the boundary between the package and nested class names.
fn render_fqn(fqn: &FqName) -> String {
    if fqn.package.is_empty() {
        fqn.class_path.join(".")
    } else {
        format!("{}::{}", fqn.package, fqn.class_path.join("."))
    }
}

/// A type declaration's identity independent of its database's interned IDs.
fn render_nominal<'db>(db: &'db dyn Db, id: TypeId<'db>) -> String {
    format!(
        "{}@{}",
        render_fqn(id.fqn_ref(db)),
        render_origin(db, id.origin_ref(db))
    )
}

/// A source location independent of its database's file IDs.
pub(super) fn function_address<'db>(
    db: &'db dyn Db,
    func: vlie_hir_queries::FunctionLoc<'db>,
) -> String {
    format!(
        "{} {:?} {:?} {:?}",
        file_path(db, func.file(db)),
        func.item_loc(db),
        func.owner(db),
        func.inner(db)
    )
}

fn file_path(db: &dyn Db, file: vlie_salsa::FileId) -> String {
    db.lookup_file(file)
        .map_or_else(|| format!("{file:?}"), |sf| sf.path(db).to_string())
}

/// `origin` with every `FileId` shown as the file's path, so two databases
/// that number their files differently still print the same text.
pub(super) fn render_origin(db: &dyn Db, origin: &vlie_salsa::DeclOrigin) -> String {
    use vlie_salsa::DeclOrigin;
    match origin {
        DeclOrigin::Source(file) => format!("Source({})", file_path(db, *file)),
        DeclOrigin::MethodTypeParams {
            file,
            top_level,
            nesting,
            member_index,
        } => format!(
            "MethodTypeParams({}, top_level={top_level}, nesting={nesting:?}, \
             member={member_index})",
            file_path(db, *file)
        ),
        DeclOrigin::InnerMethodTypeParams {
            class_origin,
            member_index,
        } => format!(
            "InnerMethodTypeParams({}, member={member_index})",
            render_origin(db, class_origin)
        ),
        DeclOrigin::Local {
            file,
            top_level,
            nesting,
            owner,
            inner,
            local_index,
        } => format!(
            "Local({}, top_level={top_level:?}, nesting={nesting:?}, owner={owner:?}, \
             inner={inner:?}, local={local_index})",
            file_path(db, *file)
        ),
        DeclOrigin::Anonymous {
            file,
            top_level,
            nesting,
            owner,
            inner,
            anon_index,
        } => format!(
            "Anonymous({}, top_level={top_level:?}, nesting={nesting:?}, owner={owner:?}, \
             inner={inner:?}, anon={anon_index})",
            file_path(db, *file)
        ),
        DeclOrigin::Schema { location, columns } => format!(
            "Schema({}, top_level={:?}, nesting={:?}, owner={:?}, inner={:?}, call={}, {columns:?})",
            file_path(db, location.file),
            location.top_level,
            location.nesting,
            location.owner,
            location.inner,
            location.call,
        ),
        other => format!("{other:?}"),
    }
}

/// The declared type parameters of `owner`, read solely from `type_decl`.
///
/// Unlike [`declared_bounds`] (which resolves bound names through the
/// enclosing class's item tree), this tracked probe depends on `type_decl`
/// alone, so it goes stale whenever `type_decl` falsely backdates even for
/// a method inside a class whose item tree changed.
#[salsa::tracked(returns(clone))]
fn declared_type_params<'db>(
    db: &'db dyn vlie_salsa::Db,
    owner: vlie_salsa::TypeId<'db>,
) -> std::sync::Arc<[vlie_declaration_types::TypeParamDecl]> {
    vlie_declaration_index::type_decl(db, owner).type_params(db)
}

/// The declared bounds of type parameter `index` of `owner`, as the
/// memoized `type_decl` gives them.
#[salsa::tracked(returns(clone))]
fn declared_bounds<'db>(
    db: &'db dyn vlie_salsa::Db,
    owner: vlie_salsa::TypeId<'db>,
    index: u16,
) -> (Vec<(vlie_salsa::FqName, vlie_salsa::DeclOrigin)>, Vec<u16>) {
    let decl = vlie_declaration_index::type_decl(db, owner);
    let bounds = decl
        .type_param_bounds(db, index as usize)
        .iter()
        .map(|b| (b.fqn(db), b.origin(db)))
        .collect();
    (
        bounds,
        decl.type_param_bound_vars(db, index as usize).to_vec(),
    )
}

/// The declared bounds of type parameter `index` of an inner-class method
/// (`DeclOrigin::InnerMethodTypeParams`), read through `vlie_hir_queries` because
/// `vlie_declaration_index::type_decl` cannot reach body-local declarations.
#[salsa::tracked(returns(clone))]
fn inner_method_bounds<'db>(
    db: &'db dyn vlie_salsa::Db,
    owner: vlie_salsa::TypeId<'db>,
    index: u16,
) -> Option<Vec<vlie_item_tree::TypeRef>> {
    let params = vlie_hir_queries::inner_method_type_params(db, owner)?;
    params.get(index as usize).map(|tp| tp.bounds.to_vec())
}

/// A type as text, built from its structure rather than its interned
/// identity, so it compares across databases. A type parameter prints its
/// owner's origin and index, which is the identity a stale memo gets
/// wrong, and also prints the bounds a tracked probe reads for that owner.
pub(super) fn render_type<'db>(db: &'db TestDb, ty: vlie_type_model::Type<'db>) -> String {
    use std::fmt::Write as _;
    use vlie_type_model::{TypeArg, TypeKind};
    let render_arg = |arg: &TypeArg<'db>| match arg {
        TypeArg::Invariant(t) => render_type(db, *t),
        TypeArg::Covariant(t) => format!("out {}", render_type(db, *t)),
        TypeArg::Contravariant(t) => format!("in {}", render_type(db, *t)),
        TypeArg::Star => "*".to_string(),
    };
    let list = |tys: &[vlie_type_model::Type<'db>]| {
        tys.iter()
            .map(|t| render_type(db, *t))
            .collect::<Vec<_>>()
            .join(",")
    };
    let nullability = ty.nullability(db.db());
    let body = match ty.kind(db.db()) {
        TypeKind::Applied { base, args, outer } => format!(
            "{}<{}>{}",
            render_nominal(db.db(), *base),
            args.iter().map(render_arg).collect::<Vec<_>>().join(","),
            outer.map_or_else(String::new, |o| format!(" in {}", render_type(db, o)))
        ),
        TypeKind::Array(elem) => format!("{}[]", render_type(db, *elem)),
        TypeKind::Function {
            receiver,
            params,
            ret,
            suspend,
        } => format!(
            "fn(suspend={suspend}, recv={}, [{}]) -> {}",
            receiver.map_or_else(String::new, |r| render_type(db, r)),
            list(params),
            render_type(db, *ret)
        ),
        TypeKind::TypeParam { owner, index } => {
            let fqn = owner.fqn_ref(db.db());
            let origin = owner.origin_ref(db.db());
            let mut text = format!(
                "TypeParam[{} / {} #{index} package={}",
                render_origin(db.db(), origin),
                fqn.class_path.join("."),
                fqn.package
            );
            match origin {
                vlie_salsa::DeclOrigin::MethodTypeParams { .. }
                | vlie_salsa::DeclOrigin::Source(_) => {
                    let decl_params = declared_type_params(db.db(), *owner);
                    let (bounds, bound_vars) = declared_bounds(db.db(), *owner, *index);
                    let bounds: Vec<String> = bounds
                        .iter()
                        .map(|(fqn, origin)| {
                            format!("{}@{}", render_fqn(fqn), render_origin(db.db(), origin))
                        })
                        .collect();
                    let _ = write!(
                        text,
                        " decl={:?} bounds=[{}] bound_vars={bound_vars:?}",
                        decl_params.get(*index as usize),
                        bounds.join(",")
                    );
                }
                vlie_salsa::DeclOrigin::InnerMethodTypeParams { .. } => {
                    let bounds = inner_method_bounds(db.db(), *owner, *index);
                    let _ = write!(text, " inner_bounds={bounds:?}");
                }
                _ => {}
            }
            text.push(']');
            text
        }
        TypeKind::Intersection(parts) => format!("&({})", list(parts)),
        TypeKind::Flexible { lower, upper } => {
            format!(
                "flex({}..{})",
                render_type(db, *lower),
                render_type(db, *upper)
            )
        }
        TypeKind::Captured {
            owner,
            index,
            upper,
            lower,
            site,
            siblings,
        } => format!(
            "capture[{} / {} #{index} upper={} lower={} site={site:?} siblings=[{}]]",
            render_origin(db.db(), owner.origin_ref(db.db())),
            render_fqn(owner.fqn_ref(db.db())),
            render_type(db, *upper),
            lower.map_or_else(|| "none".to_string(), |l| render_type(db, l)),
            siblings
                .iter()
                .map(|sibling| format!(
                    "#{} upper={} lower={}",
                    sibling.index,
                    render_type(db, sibling.upper),
                    sibling
                        .lower
                        .map_or_else(|| "none".to_string(), |l| render_type(db, l)),
                ))
                .collect::<Vec<_>>()
                .join(", "),
        ),
        other => format!("{other:?}"),
    };
    format!("{body}/{nullability:?}")
}

/// A resolved definition as text, by the owner's structure and the member
/// index, since the interned ids differ between databases.
fn render_def<'db>(db: &'db TestDb, def: &vlie_hir_queries::DefId<'db>) -> String {
    use vlie_hir_queries::DefKind;
    let member = |tag: &str, m: &vlie_hir_queries::MemberId<'db>| {
        format!("{tag} {}#{}", render_nominal(db.db(), m.owner), m.index)
    };
    match def.kind {
        DefKind::Type(t) => format!("type {}", render_nominal(db.db(), t)),
        DefKind::TypeAlias(loc) => {
            use vlie_declaration_index::TypeAliasLoc;
            match loc {
                TypeAliasLoc::Source { file, item_index } => {
                    format!("alias {}#{item_index}", file_path(db.db(), file))
                }
                TypeAliasLoc::Member { owner, index } => {
                    format!("member alias {}#{index}", render_nominal(db.db(), owner))
                }
                TypeAliasLoc::Library { facade, index } => {
                    format!("library alias {}#{index}", render_nominal(db.db(), facade))
                }
            }
        }
        DefKind::Package(name) => format!("package {}", name.text(db.db())),
        DefKind::Function(m) => member("fn", &m),
        DefKind::Field(m) => member("field", &m),
        DefKind::Property(m) => member("prop", &m),
        DefKind::Constructor(m) => member("ctor", &m),
        DefKind::Local {
            body_owner,
            binding,
        } => format!(
            "local {} in {}",
            binding.into_raw().into_u32(),
            function_address(db.db(), body_owner)
        ),
        DefKind::TypeParam { owner, index } => {
            format!("typaram {}#{index}", render_nominal(db.db(), owner))
        }
    }
}

/// The inference of every function of `sf`, as text: each local's and
/// expression's type and each resolved call's target, which is where a
/// method type parameter's identity reaches a Salsa-stored result, and
/// the return type a Kotlin expression body infers for itself.
pub(super) fn observe_inference(db: &TestDb, sf: vlie_salsa::SourceFile, out: &mut Vec<String>) {
    for func in vlie_hir_queries::file_functions(db.db(), sf).iter() {
        let inference = vlie_inference_bodies::inference(db.db(), *func);
        let slot = out.len();
        for (binding, ty) in inference.binding_types.iter() {
            out.push(format!(
                "binding {slot}.{}: {}",
                binding.into_raw().into_u32(),
                render_type(db, *ty)
            ));
        }
        for (expr, ty) in inference.expr_types.iter() {
            out.push(format!(
                "expr {slot}.{}: {}",
                expr.into_raw().into_u32(),
                render_type(db, ty)
            ));
        }
        for (expr, def) in inference.call_resolutions.iter() {
            out.push(format!(
                "call {slot}.{}: {}",
                expr.into_raw().into_u32(),
                render_def(db, def)
            ));
        }
        for (expr, def) in inference.operator_resolutions() {
            out.push(format!(
                "operator {slot}.{}: {}",
                expr.into_raw().into_u32(),
                render_def(db, def)
            ));
        }
        if sf.language(db.db()) == vlie_salsa::Language::Kotlin {
            let ret = vlie_inference_bodies::fn_inferred_return_type(db.db(), *func);
            out.push(format!(
                "inferred return {slot}: {}",
                ret.map_or_else(|| "none".to_string(), |t| render_type(db, t))
            ));
        }
    }
}

#[test]
fn rendered_declarations_preserve_identity_across_databases() {
    use vlie_hir_queries::{DefId, DefKind, MemberId};
    use vlie_salsa::{DeclOrigin, FqName, TypeId};
    use vlie_type_model::{Nullability, Type, TypeKind};

    let db = TestDb::new();
    let bytecode = |package: &str| {
        TypeId::new(
            db.db(),
            DeclOrigin::Bytecode,
            FqName::from_segments(package, &["Shared"]),
        )
    };
    let first = bytecode("first");
    let second = bytecode("second");
    let applied = |base| {
        render_type(
            &db,
            Type::new(
                db.db(),
                TypeKind::Applied {
                    base,
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            ),
        )
    };
    assert_ne!(
        applied(first),
        applied(second),
        "same-named bytecode classes in different packages have distinct types"
    );
    let nested = TypeId::new(
        db.db(),
        DeclOrigin::Bytecode,
        FqName::from_segments("first", &["Shared", "Nested"]),
    );
    let top_level = TypeId::new(
        db.db(),
        DeclOrigin::Bytecode,
        FqName::from_segments("first.Shared", &["Nested"]),
    );
    assert_ne!(
        applied(nested),
        applied(top_level),
        "the boundary between package and nested class names is significant"
    );
    let member = |owner| render_def(&db, &DefId::new(DefKind::Function(MemberId::new(owner, 0))));
    assert_ne!(
        member(first),
        member(second),
        "same-index methods of those classes have distinct owners"
    );

    let other_db = TestDb::new();
    // Insert the classes in a different order so the local identities
    // of the same declaration need not agree across databases.
    TypeId::new(
        other_db.db(),
        DeclOrigin::Bytecode,
        FqName::from_segments("second", &["Shared"]),
    );
    let other_first = TypeId::new(
        other_db.db(),
        DeclOrigin::Bytecode,
        FqName::from_segments("first", &["Shared"]),
    );
    let alias = |facade| {
        DefId::new(DefKind::TypeAlias(
            vlie_declaration_index::TypeAliasLoc::Library { facade, index: 0 },
        ))
    };
    assert_eq!(
        render_def(&db, &alias(first)),
        render_def(&other_db, &alias(other_first)),
        "corresponding aliases compare by their declarations"
    );

    let (mut locals, file) = TestDb::single_java(
        "class A { int first(int x) { return x; } int second(int x) { return x; } }",
    );
    locals.seal_workspace();
    let local = |index| {
        let body_owner = vlie_hir_queries::FunctionLoc::of_member(
            locals.db(),
            file.file_id(locals.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            index,
        );
        let body = vlie_hir_queries::function_body(locals.db(), body_owner);
        let binding = body
            .body
            .bindings
            .iter()
            .find(|(_, binding)| binding.name == "x")
            .expect("one parameter")
            .0;
        (
            binding.into_raw().into_u32(),
            render_def(
                &locals,
                &DefId::new(DefKind::Local {
                    body_owner,
                    binding,
                }),
            ),
        )
    };
    let first_local = local(0);
    let second_local = local(1);
    assert_eq!(first_local.0, second_local.0);
    assert_ne!(
        first_local.1, second_local.1,
        "same-index bindings in different methods have distinct owners"
    );
}

#[test]
fn schema_identity_uses_file_path_call_and_ordered_columns() {
    use vlie_salsa::{BodyOwner, DeclOrigin, Language, SchemaLocation};

    let render = |pad, call, columns: [&str; 2]| {
        let mut db = TestDb::new();
        if pad {
            db.add_kotlin("class Unrelated");
        }
        let (_, file) = db.add_file_at("Schema.kt", "fun frame() {}", Language::Kotlin);
        db.seal_workspace();
        let origin = DeclOrigin::Schema {
            location: SchemaLocation {
                file,
                top_level: Some(0),
                nesting: Box::default(),
                owner: BodyOwner::Member(0),
                inner: Box::default(),
                call,
            },
            columns: columns.map(smol_str::SmolStr::new).into(),
        };
        (file, render_origin(db.db(), &origin))
    };
    let (a, first) = render(false, 0, ["a", "b"]);
    let (b, other) = render(true, 0, ["a", "b"]);
    assert_ne!(a, b);
    assert_eq!(first, other);
    assert_ne!(first, render(false, 1, ["a", "b"]).1);
    assert_ne!(first, render(false, 0, ["b", "a"]).1);
}
