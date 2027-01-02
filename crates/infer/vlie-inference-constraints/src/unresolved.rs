// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether a type names something that did not resolve.

use vlie_salsa::Db;
use vlie_type_model::{Type, TypeKind};

/// Whether `ty` is or contains [`TypeKind::Error`] or an unresolved user class
/// (`DeclOrigin::Error`), excluding synthetic Kotlin builtins such as
/// `kotlin.Any` and `kotlin.Nothing` that carry no `.class` file of their own.
pub fn contains_unresolved_type<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    if !ty.has_error(db) {
        return false;
    }
    let mut visited = rustc_hash::FxHashSet::default();
    let mut work = vec![ty];
    while let Some(current) = work.pop() {
        db.unwind_if_revision_cancelled();
        if !current.has_error(db) || !visited.insert(current) {
            continue;
        }
        match current.kind(db) {
            TypeKind::Error => return true,
            TypeKind::Applied { base, args, outer } => {
                let fqn = base.fqn(db);
                let is_kotlin_builtin = fqn.package.as_str() == "kotlin"
                    && fqn.class_path.len() == 1
                    && vlie_declaration_index::kotlin_builtin_type_id(
                        db,
                        fqn.class_path[0].as_str(),
                    ) == Some(*base);
                if matches!(base.origin(db), vlie_salsa::DeclOrigin::Error)
                    && !base.is(db, vlie_salsa::WellKnownType::KotlinAny)
                    && !base.is(db, vlie_salsa::WellKnownType::KotlinNothing)
                    && !base.is(db, vlie_salsa::WellKnownType::JavaLangObject)
                    && !is_kotlin_builtin
                {
                    return true;
                }
                for arg in args.iter() {
                    if let Some(inner) = arg.inner() {
                        work.push(inner);
                    }
                }
                if let Some(outer) = outer {
                    work.push(*outer);
                }
            }
            TypeKind::Array(elem) => work.push(*elem),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                if let Some(receiver) = receiver {
                    work.push(*receiver);
                }
                work.extend(params.iter().copied());
                work.push(*ret);
            }
            TypeKind::Intersection(parts) => work.extend(parts.iter().copied()),
            TypeKind::Flexible { lower, upper } => {
                work.push(*lower);
                work.push(*upper);
            }
            captured @ TypeKind::Captured { .. } => {
                work.extend(captured.capture_bounds());
            }
            _ => {}
        }
    }
    false
}
