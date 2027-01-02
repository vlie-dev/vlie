// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A Java annotation class as Kotlin calls it. It declares no constructor:
//! its elements are the parameters.

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_binary_declarations::KotlinValueParam;
use vlie_declaration_types::{DeclKind, MemberDeclKind};
use vlie_hir_queries::{DefKind, Expr, MemberId};
use vlie_item_tree::{Modifiers, Name, TypeRef};
use vlie_salsa::TypeId;
use vlie_type_model::Nullability;

use super::arguments::{Lambda, Parameters};
use super::candidates::{call_expr, constructed, dotted_name};
use super::members::members;
use super::{Overload, render_signature};
use vlie_ide_declaration_rendering::render::{TypeArguments, array_element, source_return_type};
use vlie_ide_symbol_queries::access::Access;
use vlie_ide_symbol_queries::navigation::type_decl;

/// The element that an argument without a name gives.
const VALUE: &str = "value";

/// The Java annotation class that the Kotlin call at `range` creates, as in an
/// argument of another annotation.
pub(super) fn called<'db>(access: &Access<'db>, range: TextRange) -> Option<TypeId<'db>> {
    let call = call_expr(access, range)?;
    let Expr::Call {
        receiver,
        method_name,
        ..
    } = &call.body.body.exprs[call.expr]
    else {
        return None;
    };
    let qualifier = match receiver {
        Some(receiver) => dotted_name(&call.body.body, *receiver)?,
        None => Vec::new(),
    };
    constructed(access, &qualifier, method_name)
}

/// The elements of `class` as a call in Kotlin passes them, `value` first, or
/// `None` where it is no annotation class of Java. `value` takes any number
/// of arguments where it is an array, and only its arguments need no name.
pub(super) fn elements<'db>(access: &Access<'db>, class: TypeId<'db>) -> Option<Overload> {
    let (db, view) = (access.db, access.view);
    let decl = type_decl(db, view, class);
    if decl.kind(db) != DeclKind::AnnotationDecl
        || vlie_ide_symbol_queries::spelling::declared_in_kotlin(db, class)
    {
        return None;
    }
    let mut elements: Vec<(Name, TypeRef)> = members(db, view, class)
        .iter()
        .filter(|member| {
            matches!(member.kind, MemberDeclKind::Method { .. })
                && !member.modifiers.contains(Modifiers::STATIC)
        })
        .filter_map(|member| {
            let id = MemberId::new(class, member.member_index);
            let mut ty = decl
                .member_type_ref(db, id.index)
                .or_else(|| source_return_type(db, view, id))?;
            to_kotlin(&mut ty);
            Some((member.name.clone(), ty))
        })
        .collect();
    elements.sort_by_key(|(name, _)| name.as_str() != VALUE);
    let value = elements.first().filter(|(name, _)| name.as_str() == VALUE);
    let vararg = value.is_some_and(|(_, ty)| matches!(ty.unannotated(), TypeRef::Array { .. }));
    let by_position = usize::from(value.is_some());
    let declared = elements
        .iter()
        .enumerate()
        .map(|(index, (name, _))| KotlinValueParam {
            name: SmolStr::new(name.as_str()),
            // Nothing ranks the one overload by what is left out.
            has_default: false,
            is_vararg: vararg && index == 0,
        })
        .collect();
    let params: Vec<(Option<String>, TypeRef)> = elements
        .into_iter()
        .enumerate()
        .map(|(index, (name, ty))| {
            let takes_many = vararg && index == 0;
            let ty = if takes_many {
                array_element(&ty).clone()
            } else {
                ty
            };
            (Some(name.to_string()), ty)
        })
        .collect();
    let mut signature = render_signature(
        class.fqn_ref(db).class_path.last()?.as_str(),
        &params,
        vararg.then_some(0),
        true,
        &TypeArguments::default(),
    );
    let symbol = DefKind::Type(class);
    signature.documentation =
        vlie_ide_declaration_rendering::hover::source_documentation(db, &symbol)
            .map(|doc| doc.to_string())
            .or_else(|| {
                vlie_ide_declaration_rendering::library::library_documentation(db, view, &symbol)
            });
    Some(Overload {
        signature,
        parameters: Parameters {
            by_position,
            ..Parameters::new(declared, Lambda::Refused)
        },
    })
}

/// Writes the type `ty` of an element as Kotlin has it: no element is null,
/// and a `Class` is a `KClass`.
fn to_kotlin(ty: &mut TypeRef) {
    let mut worklist = vec![ty];
    while let Some(current) = worklist.pop() {
        let current = current.unannotated_mut();
        if let TypeRef::Array { nullable, .. } | TypeRef::Named { nullable, .. } = current {
            *nullable = Nullability::NotNull;
        }
        match current {
            TypeRef::Array { element, .. } => worklist.push(element),
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                qualifier_args,
                ..
            } => {
                if name.as_str() == "Class"
                    && (qualifier.is_empty()
                        || qualifier.iter().map(Name::as_str).eq(["java", "lang"]))
                {
                    *qualifier = Box::default();
                    *qualifier_args = Box::default();
                    *name = Name::new("KClass");
                }
                for arg in type_args.iter_mut() {
                    worklist.push(arg);
                }
                for args in qualifier_args.iter_mut() {
                    for arg in args.iter_mut() {
                        worklist.push(arg);
                    }
                }
            }
            TypeRef::Wildcard {
                bound: Some((_, bound)),
                ..
            } => worklist.push(bound),
            _ => {}
        }
    }
}
