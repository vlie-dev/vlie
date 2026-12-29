// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Types, definitions and inference results as text that compares across
//! databases: a file prints as its path, never as its `FileId`.

use vlie_salsa::{Db, TestDb};

/// `origin` with every `FileId` shown as the file's path, so two databases
/// that number their files differently still print the same text.
pub(super) fn render_origin(db: &dyn Db, origin: &vlie_salsa::DeclOrigin) -> String {
    use vlie_salsa::DeclOrigin;
    let file_path = |file: vlie_salsa::FileId| {
        db.lookup_file(file)
            .map_or_else(|| format!("{file:?}"), |sf| sf.path(db).to_string())
    };
    match origin {
        DeclOrigin::Source(file) => format!("Source({})", file_path(*file)),
        DeclOrigin::MethodTypeParams {
            file,
            top_level,
            nesting,
            member_index,
        } => format!(
            "MethodTypeParams({}, top_level={top_level}, nesting={nesting:?}, \
             member={member_index})",
            file_path(*file)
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
            file_path(*file)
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
            file_path(*file)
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
) -> std::sync::Arc<[vlie_def::TypeParamDecl]> {
    vlie_def::type_decl(db, owner).type_params(db)
}

/// The declared bounds of type parameter `index` of `owner`, as the
/// memoized `type_decl` gives them.
#[salsa::tracked(returns(clone))]
fn declared_bounds<'db>(
    db: &'db dyn vlie_salsa::Db,
    owner: vlie_salsa::TypeId<'db>,
    index: u16,
) -> (Vec<(vlie_salsa::FqName, vlie_salsa::DeclOrigin)>, Vec<u16>) {
    let decl = vlie_def::type_decl(db, owner);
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
/// (`DeclOrigin::InnerMethodTypeParams`), read through `vlie_hir` because
/// `vlie_def::type_decl` cannot reach body-local declarations.
#[salsa::tracked(returns(clone))]
fn inner_method_bounds<'db>(
    db: &'db dyn vlie_salsa::Db,
    owner: vlie_salsa::TypeId<'db>,
    index: u16,
) -> Option<Vec<vlie_def::TypeRef>> {
    let params = vlie_hir::inner_method_type_params(db, owner)?;
    params.get(index as usize).map(|tp| tp.bounds.to_vec())
}

/// A type as text, built from its structure rather than its interned
/// identity, so it compares across databases. A type parameter prints its
/// owner's origin and index, which is the identity a stale memo gets
/// wrong, and also prints the bounds a tracked probe reads for that owner.
pub(super) fn render_type<'db>(db: &'db TestDb, ty: vlie_types::Type<'db>) -> String {
    use std::fmt::Write as _;
    use vlie_types::{TypeArg, TypeKind};
    let render_arg = |arg: &TypeArg<'db>| match arg {
        TypeArg::Invariant(t) => render_type(db, *t),
        TypeArg::Covariant(t) => format!("out {}", render_type(db, *t)),
        TypeArg::Contravariant(t) => format!("in {}", render_type(db, *t)),
        TypeArg::Star => "*".to_string(),
    };
    let list = |tys: &[vlie_types::Type<'db>]| {
        tys.iter()
            .map(|t| render_type(db, *t))
            .collect::<Vec<_>>()
            .join(",")
    };
    let nullability = ty.nullability(db.db());
    let body = match ty.kind(db.db()) {
        TypeKind::Applied { base, args, outer } => format!(
            "{}@{}<{}>{}",
            base.fqn(db.db()).class_path.join("."),
            render_origin(db.db(), &base.origin(db.db())),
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
            let mut text = format!(
                "TypeParam[{} / {} #{index}",
                render_origin(db.db(), &owner.origin(db.db())),
                owner.fqn(db.db()).class_path.join(".")
            );
            match owner.origin(db.db()) {
                vlie_salsa::DeclOrigin::MethodTypeParams { .. }
                | vlie_salsa::DeclOrigin::Source(_) => {
                    let decl_params = declared_type_params(db.db(), *owner);
                    let (bounds, bound_vars) = declared_bounds(db.db(), *owner, *index);
                    let bounds: Vec<String> = bounds
                        .iter()
                        .map(|(fqn, origin)| {
                            format!(
                                "{}@{}",
                                fqn.class_path.join("."),
                                render_origin(db.db(), origin)
                            )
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
        TypeKind::Alias {
            alias_id,
            expansion,
        } => format!(
            "alias {} = {}",
            alias_id.fqn(db.db()).class_path.join("."),
            render_type(db, *expansion)
        ),
        TypeKind::Captured {
            owner,
            index,
            upper,
            lower,
            site,
            siblings,
        } => format!(
            "capture[{} / {} #{index} upper={} lower={} site={site:?} siblings=[{}]]",
            render_origin(db.db(), &owner.origin(db.db())),
            owner.fqn(db.db()).class_path.join("."),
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
fn render_def<'db>(db: &'db TestDb, def: &vlie_hir::DefId<'db>) -> String {
    use vlie_hir::DefKind;
    let member = |tag: &str, m: &vlie_hir::MemberId<'db>| {
        format!(
            "{tag} {}@{}#{}",
            m.owner.fqn(db.db()).class_path.join("."),
            render_origin(db.db(), &m.owner.origin(db.db())),
            m.index
        )
    };
    match def.kind {
        DefKind::Type(t) => format!(
            "type {}@{}",
            t.fqn(db.db()).class_path.join("."),
            render_origin(db.db(), &t.origin(db.db()))
        ),
        DefKind::TypeAlias(loc) => format!("alias {loc:?}"),
        DefKind::Package(name) => format!("package {}", name.text(db.db())),
        DefKind::Function(m) => member("fn", &m),
        DefKind::Field(m) => member("field", &m),
        DefKind::Property(m) => member("prop", &m),
        DefKind::Constructor(m) => member("ctor", &m),
        DefKind::Local { binding, .. } => format!("local {}", binding.into_raw().into_u32()),
        DefKind::TypeParam { owner, index } => format!(
            "typaram {}@{}#{index}",
            owner.fqn(db.db()).class_path.join("."),
            render_origin(db.db(), &owner.origin(db.db()))
        ),
    }
}

/// The inference of every function of `sf`, as text: each local's and
/// expression's type and each resolved call's target, which is where a
/// method type parameter's identity reaches a Salsa-stored result, and
/// the return type a Kotlin expression body infers for itself.
pub(super) fn observe_inference(db: &TestDb, sf: vlie_salsa::SourceFile, out: &mut Vec<String>) {
    for func in vlie_hir::file_functions(db.db(), sf).iter() {
        let inference = vlie_infer::inference(db.db(), *func);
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
            let ret = vlie_infer::fn_inferred_return_type(db.db(), *func);
            out.push(format!(
                "inferred return {slot}: {}",
                ret.map_or_else(|| "none".to_string(), |t| render_type(db, t))
            ));
        }
    }
}
