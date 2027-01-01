// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What Java asks of the changed declarations themselves: functional
//! interfaces, records, access, and delegating overloads.

use smol_str::SmolStr;
use vlie_core::JavaVersion;
use vlie_declaration_types::DeclKind;
use vlie_inference_bodies::SubtypeChecker;
use vlie_salsa::Db;
use vlie_type_model::{Nullability, Type, TypeKind};

use super::clash::{
    ParamSource, ResolvedParam, ResolvedReturn, ResolvedSignature, erasures_equal,
    existing_erased_params, is_record_component, record_component_erasures,
};
use super::family::FamilyMember;
use super::options::AccessModifier;
use crate::navigation::type_decl;
use crate::refactor::change_signature::Refusal;

fn invalid(reason: &'static str) -> Refusal {
    Refusal::InvalidOption(SmolStr::new_static(reason))
}

/// Checks that Java allows each member of `family` the signature `sig`.
///
/// # Errors
/// Returns [`Refusal::Lambda`] where a lambda can implement the method,
/// [`Refusal::InvalidAccess`] for an access the declaration can't have, and
/// [`Refusal::InvalidOption`] for what a record's members or a delegating
/// overload can't do.
pub(super) fn check_declaration_rules<'db>(
    db: &'db dyn Db,
    family: &[FamilyMember<'db>],
    sig: &ResolvedSignature<'db>,
) -> Result<(), Refusal> {
    check_functional_interface(db, family, sig)?;
    check_record_member(db, family, sig)?;
    check_access_rules(db, family, sig)?;
    if sig.keep_delegating_overload {
        check_delegating_rules(db, family, sig)?;
    }
    Ok(())
}

/// Refuses changing the functional shape of an abstract method when a lambda
/// can implement its interface or a workspace subtype.
fn check_functional_interface(
    db: &dyn Db,
    family: &[FamilyMember<'_>],
    sig: &ResolvedSignature<'_>,
) -> Result<(), Refusal> {
    // A lambda's body can throw what the method declares.
    if !sig.shape_changed && sig.removed_checked_exceptions.is_empty() || sig.is_constructor {
        return Ok(());
    }
    let functional = family.iter().any(|entry| {
        entry.is_abstract
            && crate::implementation::has_functional_interface(db, entry.view, entry.owner)
    });
    if functional {
        return Err(Refusal::Lambda);
    }
    Ok(())
}

/// Refuses what a record fixes for its canonical constructor and its
/// accessors (JLS 8.10.3, 8.10.4): both follow the record's components.
fn check_record_member<'db>(
    db: &'db dyn Db,
    family: &[FamilyMember<'db>],
    sig: &ResolvedSignature<'db>,
) -> Result<(), Refusal> {
    for entry in family {
        let class = type_decl(db, entry.view, entry.owner);
        if class.kind(db) != DeclKind::Record {
            continue;
        }
        if !entry.is_constructor {
            let accessor =
                sig.old_param_count == 0 && is_record_component(db, entry.owner, &sig.old_name);
            if accessor
                && (sig.name_changed
                    || sig.params_changed
                    || sig.return_type.is_some()
                    || sig.throws.as_ref().is_some_and(|throws| !throws.is_empty())
                    || sig.access.is_some())
            {
                return Err(invalid(
                    "a record's accessor follows its component; change the component instead",
                ));
            }
            continue;
        }
        let components = record_component_erasures(db, entry);
        let params = existing_erased_params(db, entry.view, entry.owner, entry.member.index);
        if !erasures_equal(&components, &params) {
            continue;
        }
        if sig.params_changed || sig.throws.as_ref().is_some_and(|throws| !throws.is_empty()) {
            return Err(invalid(
                "a record's canonical constructor follows its components; change the components \
                 instead",
            ));
        }
        let least = AccessModifier::from_visibility(class.visibility(db));
        if sig.access.is_some_and(|access| access < least) {
            return Err(Refusal::InvalidAccess);
        }
    }
    Ok(())
}

fn check_access_rules(
    db: &dyn Db,
    family: &[FamilyMember<'_>],
    sig: &ResolvedSignature<'_>,
) -> Result<(), Refusal> {
    let Some(new_access) = sig.access else {
        return Ok(());
    };
    if sig.is_constructor {
        // JLS 8.9.2: no enum constructor is `public` or `protected`.
        let of_enum = family
            .first()
            .is_some_and(|entry| type_decl(db, entry.view, entry.owner).kind(db) == DeclKind::Enum);
        return if of_enum && new_access > AccessModifier::Package {
            Err(Refusal::InvalidAccess)
        } else {
            Ok(())
        };
    }
    let interface = family.iter().any(|m| m.is_interface_member);
    let allowed = match new_access {
        AccessModifier::Public => true,
        AccessModifier::Protected => !interface,
        // A class of another package can't override a package-private method.
        AccessModifier::Package => {
            let mut packages = family.iter().map(|m| m.owner.fqn(db).package);
            let first = packages.next();
            !interface && packages.all(|package| Some(package) == first)
        }
        AccessModifier::Private => {
            family.len() == 1
                && !family[0].is_abstract
                && (!interface || release(db, &family[0]) >= JavaVersion(9))
        }
    };
    if allowed {
        Ok(())
    } else {
        Err(Refusal::InvalidAccess)
    }
}

fn release(db: &dyn Db, entry: &FamilyMember<'_>) -> JavaVersion {
    vlie_salsa::resolve_target_versions(db, entry.file.file_id(db)).java
}

fn check_delegating_rules<'db>(
    db: &'db dyn Db,
    family: &[FamilyMember<'db>],
    sig: &ResolvedSignature<'db>,
) -> Result<(), Refusal> {
    let Some(primary) = family.first() else {
        return Ok(());
    };
    let mut checker = SubtypeChecker::new(db, primary.view);
    match &sig.return_type {
        Some(ResolvedReturn::Void) if !sig.old_is_void => {
            return Err(invalid(
                "a delegating overload cannot return a value from a void method",
            ));
        }
        Some(ResolvedReturn::Type(semantic))
            if sig
                .old_return_type
                .is_some_and(|old| !checker.is_assignable(*semantic, old)) =>
        {
            return Err(invalid(
                "new return type is not assignable to the delegating overload's return type",
            ));
        }
        _ => {}
    }
    for param in &sig.params {
        if !forwards(db, sig, param, &mut checker) {
            return Err(invalid(
                "old parameter type is not assignable to the new parameter type in the \
                 delegating overload",
            ));
        }
    }
    let interfaces: Vec<_> = family
        .iter()
        .filter(|m| m.is_root && m.is_interface_member)
        .collect();
    if interfaces.iter().any(|m| release(db, m) < JavaVersion(8)) {
        return Err(invalid(
            "interface delegating overloads require Java 8 or later",
        ));
    }
    // The family joins two interfaces through a class that implements both,
    // which would inherit two default methods (JLS 8.4.8.4).
    if interfaces.len() > 1 {
        return Err(invalid(
            "a class would inherit a delegating overload from each of its interfaces",
        ));
    }
    Ok(())
}

/// The type a parameter has inside its method.
fn inside<'db>(db: &'db dyn Db, ty: Type<'db>, vararg: bool) -> Type<'db> {
    if vararg {
        Type::new(db, TypeKind::Array(ty), Nullability::NotNull)
    } else {
        ty
    }
}

/// What the old parameter at `index` is inside its method.
fn old_parameter<'db>(
    db: &'db dyn Db,
    sig: &ResolvedSignature<'db>,
    index: usize,
) -> Option<Type<'db>> {
    let ty = sig.old_param_types.get(index).copied().flatten()?;
    Some(inside(db, ty, sig.old_param_varargs[index]))
}

/// Whether the delegating overload can pass what `param` takes.
fn forwards<'db>(
    db: &'db dyn Db,
    sig: &ResolvedSignature<'db>,
    param: &ResolvedParam<'db>,
    checker: &mut SubtypeChecker<'db>,
) -> bool {
    let ParamSource::Existing(index) = param.source else {
        return true;
    };
    if !param.type_changed && !param.vararg_changed {
        return true;
    }
    let (Some(old), Some(element)) = (old_parameter(db, sig, index), sig.element_type(param))
    else {
        return true;
    };
    checker.is_assignable(old, inside(db, element, param.is_vararg))
        || param.is_vararg && !sig.old_param_varargs[index] && checker.is_assignable(old, element)
}

/// Checks that the kept overload calls the changed method and not itself.
/// The two have different signatures by now.
///
/// # Errors
/// Returns [`Refusal::InvalidOption`] when it could call itself.
pub(super) fn check_delegating_call<'db>(
    db: &'db dyn Db,
    family: &[FamilyMember<'db>],
    sig: &ResolvedSignature<'db>,
) -> Result<(), Refusal> {
    let Some(first) = family.first().filter(|_| sig.keep_delegating_overload) else {
        return Ok(());
    };
    if calls_itself(db, sig, &mut SubtypeChecker::new(db, first.view)) {
        return Err(invalid(
            "the delegating overload would call itself; change the name or the number of \
             parameters",
        ));
    }
    Ok(())
}

/// Whether the overload with the old signature takes the arguments that its
/// own body passes, so that the call there can mean itself.
fn calls_itself<'db>(
    db: &'db dyn Db,
    sig: &ResolvedSignature<'db>,
    checker: &mut SubtypeChecker<'db>,
) -> bool {
    if sig.name_changed {
        return false;
    }
    let passed: Vec<Option<Type<'db>>> = sig
        .params
        .iter()
        .filter_map(|param| match &param.source {
            ParamSource::Existing(index) => Some(old_parameter(db, sig, *index)),
            ParamSource::Added { default } => default.as_ref().map(|default| default.ty),
        })
        .collect();
    let count = sig.old_param_count;
    let mut fits =
        |argument: Option<Type<'db>>, parameter: Option<Type<'db>>| match (argument, parameter) {
            (Some(argument), Some(parameter)) => checker.is_assignable(argument, parameter),
            _ => true,
        };
    if passed.len() == count
        && passed
            .iter()
            .enumerate()
            .all(|(index, &argument)| fits(argument, old_parameter(db, sig, index)))
    {
        return true;
    }
    let variadic = sig.old_param_varargs.last() == Some(&true);
    variadic
        && passed.len() + 1 >= count
        && passed.iter().enumerate().all(|(index, &argument)| {
            let element = sig.old_param_types[index.min(count - 1)];
            fits(argument, element)
        })
}
