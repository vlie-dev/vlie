// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks whether a type and the members reachable from it are visible to the consumer.

use vlie_salsa::DeclOrigin;
use vlie_type_model::{Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// `ty`, a type a Java member declared in `declaring_file` names in its
/// signature, as the file under inference sees it. The declaration's imports
/// determine the binary name, but a consuming compilation can supply its own
/// definition of that class (a versioned source overlay), and reading the
/// member's descriptor there selects that definition. So when several
/// compilations define the named top-level class, the one visible to the
/// consuming file takes its place, with the same type arguments and
/// nullness, before any member is looked up on it.
pub fn consumer_visible_type<'db>(
    ctx: &InferenceContext<'db>,
    declaring_file: vlie_salsa::FileId,
    ty: Type<'db>,
) -> Type<'db> {
    let db = ctx.db;
    let TypeKind::Applied {
        base,
        args,
        outer: None,
    } = ty.kind(db)
    else {
        return ty;
    };
    if !vlie_inference_context::utils::is_java(ctx)
        || declaring_file == ctx.file
        || !matches!(base.origin(db), DeclOrigin::Source(_))
    {
        return ty;
    }
    let fqn = base.fqn(db);
    if let [name] = &fqn.class_path[..]
        && vlie_declaration_index::workspace_type_index(db)
            .lookup(&fqn.package, name)
            .len()
            > 1
        && let Some(visible) =
            vlie_declaration_index::resolve_type_id_from(db, ctx.file, &fqn.package, name)
        && visible != *base
    {
        return Type::new(
            db,
            TypeKind::Applied {
                base: visible,
                args: args.clone(),
                outer: None,
            },
            ty.nullability(db),
        );
    }
    ty
}

/// Like [`vlie_inference_context::utils::supertypes_fully_resolved`], but a
/// **Kotlin builtin** ancestor (`Int`,
/// `String`, `Any`, …) counts as fully known rather than an opaque gap — its stub
/// metadata is loaded from `.kotlin_builtins`, so its member table (and hence any
/// `invoke` operator) is completely readable. Used by callability analysis, where
/// the builtin value types are exactly the common non-source callees. Any other
/// classpath (bytecode) ancestor remains an unknown gap.
pub fn member_closure_complete<'db>(ctx: &InferenceContext<'db>, receiver_t: Type<'db>) -> bool {
    // The class of a function type declares `invoke` alone, and its
    // supertypes nothing beyond `Any`.
    if let TypeKind::Applied { base, .. } = receiver_t.kind(ctx.db)
        && vlie_type_views::function_class::is_kotlin_function_class(ctx.db, *base)
    {
        return true;
    }
    let mut chain = vec![receiver_t];
    chain.extend(
        vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, receiver_t)
            .iter()
            .copied(),
    );

    for ty in chain {
        match ty.kind(ctx.db) {
            TypeKind::Function { .. } if !vlie_inference_context::utils::is_java(ctx) => continue,
            TypeKind::Applied { base, .. } => match base.origin(ctx.db) {
                DeclOrigin::Source(_) | DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => {
                    if !vlie_name_resolution::resolved_supertypes_complete(ctx.db, *base) {
                        return false;
                    }
                }
                _ => {
                    // A builtin's member table is complete; any other bytecode ancestor
                    // is an unknown gap.
                    if vlie_declaration_index::is_kotlin_builtin(&base.fqn(ctx.db)) {
                        continue;
                    }
                    return false;
                }
            },
            // A non-nominal ancestor (type parameter, intersection, …) cannot be
            // inspected for members here — treat as an unknown gap.
            _ => return false,
        }
    }
    true
}

/// Push child [`Type`]s of `ty` onto an iterative post-order traversal stack.
pub fn push_type_children<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: Type<'db>,
    include_capture_bounds: bool,
    stack: &mut Vec<(Type<'db>, bool)>,
) {
    match ty.kind(db) {
        TypeKind::Applied { args, outer, .. } => {
            if let Some(outer) = outer {
                stack.push((*outer, false));
            }
            for arg in args {
                if let Some(inner) = arg.inner() {
                    stack.push((inner, false));
                }
            }
        }
        TypeKind::Array(elem) => stack.push((*elem, false)),
        TypeKind::Intersection(parts) => {
            for part in parts {
                stack.push((*part, false));
            }
        }
        TypeKind::Function {
            receiver,
            params,
            ret,
            ..
        } => {
            if let Some(r) = receiver {
                stack.push((*r, false));
            }
            for param in params {
                stack.push((*param, false));
            }
            stack.push((*ret, false));
        }
        TypeKind::Flexible { lower, upper } => {
            stack.push((*lower, false));
            stack.push((*upper, false));
        }
        captured @ TypeKind::Captured { .. } if include_capture_bounds => {
            for bound in captured.capture_bounds() {
                stack.push((bound, false));
            }
        }
        _ => {}
    }
}
