// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The definitions a result names for what the walk resolved, and the tables
//! it publishes as they are.

use vlie_hir_queries::{
    CompoundAssignOperator, DefId, DefKind, ExprId, FunctionLoc, ImplicitReturnRead,
    InferenceResult, MemberId, SchemaColumnSource, SchemaSources, TypeName,
};
use vlie_inference_context::InferenceContext;
use vlie_item_tree::{Name, PackageName};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{Db, FileId, SourceFile, TypeId};

use super::{argument, body_calling, int, kotlin, local};
use crate::support::{at, call_of, class_id, context, context_of, finished};

const SOURCE: &str = "fun f(p: Int) { first(p); second(); third() }
val top = 1
class Box<T> { constructor()
 val property = 1
 fun function() {} }";

/// What a name is, in words a failed assertion can show.
fn shown(definition: Option<DefId<'_>>) -> String {
    let Some(definition) = definition else {
        return "nothing".to_string();
    };
    match definition.kind {
        DefKind::Type(_) => "a type".to_string(),
        DefKind::Function(member) => format!("function {}", member.index),
        DefKind::Constructor(member) => format!("constructor {}", member.index),
        DefKind::Property(member) => format!("property {}", member.index),
        DefKind::Field(member) => format!("field {}", member.index),
        DefKind::Local { .. } => "a local".to_string(),
        _ => "something else".to_string(),
    }
}

struct Table {
    name: &'static str,
    /// The kind of a member that its class doesn't list.
    implied: &'static str,
    record: for<'db> fn(&mut InferenceContext<'db>, ExprId<'db>, (TypeId<'db>, u32)),
    read: for<'a, 'db> fn(&'a InferenceResult<'db>, ExprId<'db>) -> Option<&'a DefId<'db>>,
}

/// Each table that names one member for an expression.
const TABLES: &[Table] = &[
    Table {
        name: "a call",
        implied: "function",
        record: |ctx, expr, member| {
            ctx.in_progress.call_resolutions.insert(expr, Some(member));
        },
        read: |result, expr| result.call_resolutions.get(expr),
    },
    Table {
        name: "a field",
        implied: "field",
        record: |ctx, expr, member| {
            ctx.in_progress.field_resolutions.insert(expr, Some(member));
        },
        read: |result, expr| result.field_resolutions.get(expr),
    },
    Table {
        name: "a method reference",
        implied: "function",
        record: |ctx, expr, member| {
            ctx.in_progress
                .method_ref_resolutions
                .insert(expr, Some(member));
        },
        read: |result, expr| result.method_ref_resolution(expr),
    },
    Table {
        name: "a creation",
        implied: "constructor",
        record: |ctx, expr, member| {
            ctx.in_progress.constructor_resolutions.insert(expr, member);
        },
        read: |result, expr| result.constructor_resolution(expr),
    },
    Table {
        name: "a delegation",
        implied: "constructor",
        record: |ctx, expr, member| {
            ctx.in_progress.delegated_constructors.insert(expr, member);
        },
        read: |result, expr| result.delegated_constructor(expr),
    },
    Table {
        name: "a setter",
        implied: "function",
        record: |ctx, expr, member| {
            ctx.update_setters.insert(expr, member);
        },
        read: |result, expr| result.update_setter(expr),
    },
    Table {
        name: "an operator",
        implied: "function",
        record: |ctx, expr, member| {
            ctx.operator_resolutions.insert(expr, member);
        },
        read: |result, expr| result.operator_resolutions_of(expr).next(),
    },
];

/// One member has one definition, whichever expression names it. A member that
/// its class doesn't list, such as one that a broken file lost, is what the
/// expression takes it for.
#[test]
fn every_table_names_a_member_by_what_its_class_declares() {
    let (db, file) = kotlin(SOURCE);
    let class = class_id(&*db, file, "Box");
    for table in TABLES {
        let of_class = ["constructor 0", "property 1", "function 2"].map(str::to_string);
        let listed = (0..).zip(of_class);
        for (index, expected) in listed.chain([(9, format!("{} 9", table.implied))]) {
            let mut ctx = context(&*db, file, 0);
            let (expr, other) = (call_of(&ctx, "first"), call_of(&ctx, "second"));
            (table.record)(&mut ctx, expr, (class, index));
            let result = finished(ctx);
            let found = (table.read)(&result, expr).copied();
            assert_eq!(shown(found), expected, "{}", table.name);
            assert!((table.read)(&result, other).is_none(), "{}", table.name);
        }
    }
}

/// The walk remembers that a name resolved to nothing. The result only has no
/// entry for it.
#[test]
fn a_failed_resolution_names_nothing() {
    let (db, file) = kotlin(SOURCE);
    let mut ctx = context(&*db, file, 0);
    let expr = call_of(&ctx, "first");
    ctx.in_progress.call_resolutions.insert(expr, None);
    ctx.in_progress.field_resolutions.insert(expr, None);
    ctx.in_progress.method_ref_resolutions.insert(expr, None);
    let result = finished(ctx);
    assert!(result.call_resolutions.get(expr).is_none());
    assert!(result.field_resolutions.get(expr).is_none());
    assert!(!result.has_extras());
}

/// The names a bare name can have in `file`, each with the definition a
/// result has for it.
fn names<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    body: FunctionLoc<'db>,
) -> Vec<(ResolvedName<'db>, String)> {
    let class = class_id(db, file, "Box");
    let parameter = local(db, body, "p");
    let in_file = file.file_id(db);
    let of_class = |member_index| ResolvedName::Member {
        owner: class,
        member_index,
    };
    let extension = |member_index| ResolvedName::Extension {
        receiver: class,
        member_index,
    };
    let function = |item_index| ResolvedName::TopLevelFn {
        file: in_file,
        item_index,
    };
    vec![
        (ResolvedName::Local(parameter), "a local".to_string()),
        (
            ResolvedName::Captured {
                owner: body,
                binding: parameter,
            },
            "a local".to_string(),
        ),
        (ResolvedName::Type(class), "a type".to_string()),
        (of_class(1), "property 1".to_string()),
        (of_class(2), "function 2".to_string()),
        (of_class(9), "field 9".to_string()),
        (extension(1), "property 1".to_string()),
        (extension(9), "field 9".to_string()),
        (function(0), "function 0".to_string()),
        (function(1), "property 1".to_string()),
        (function(9), "function 9".to_string()),
        (
            ResolvedName::TopLevelFn {
                file: FileId::new(4_000),
                item_index: 0,
            },
            "nothing".to_string(),
        ),
        (
            ResolvedName::ScriptProperty {
                file: in_file,
                item_index: 1,
            },
            "nothing".to_string(),
        ),
        (
            ResolvedName::Package(PackageName(Box::new([Name::new("p")]))),
            "nothing".to_string(),
        ),
        (ResolvedName::Error, "nothing".to_string()),
    ]
}

/// A name that stands for no declaration of its own, such as the package that
/// qualifies another, has no entry.
#[test]
fn a_bare_name_has_the_definition_it_resolved_to() {
    let (db, file) = kotlin(SOURCE);
    let body = body_calling(&*db, file, "first");
    for (name, expected) in names(&*db, file, body) {
        let mut ctx = context_of(&*db, file, body);
        let expr = argument(&ctx, "first");
        ctx.in_progress.path_resolutions.insert(expr, name.clone());
        let found = finished(ctx).path_resolutions.get(expr).copied();
        assert_eq!(shown(found), expected, "{name:?}");
    }
}

/// A name leads to the local of the body that declares it, and a top-level
/// function to the class that holds the functions of its file.
#[test]
fn a_definition_belongs_to_its_declaration() {
    let (db, file) = kotlin(SOURCE);
    let body = body_calling(&*db, file, "first");
    let ctx = context_of(&*db, file, body);
    let (own, captured, top) = (
        argument(&ctx, "first"),
        call_of(&ctx, "second"),
        call_of(&ctx, "third"),
    );
    let parameter = local(&*db, body, "p");
    let member = body_calling_member(&*db, file);
    let mut ctx = ctx;
    for (expr, name) in [
        (own, ResolvedName::Local(parameter)),
        (
            captured,
            ResolvedName::Captured {
                owner: member,
                binding: parameter,
            },
        ),
        (
            top,
            ResolvedName::TopLevelFn {
                file: file.file_id(&*db),
                item_index: 0,
            },
        ),
    ] {
        ctx.in_progress.path_resolutions.insert(expr, name);
    }
    let result = finished(ctx);
    let of = |body_owner| DefKind::Local {
        body_owner,
        binding: parameter,
    };
    let facade = vlie_declaration_index::source_facade(&*db, file).expect("the facade");
    assert!(result.path_resolutions.get(own) == Some(&DefId::new(of(body))));
    assert!(result.path_resolutions.get(captured) == Some(&DefId::new(of(member))));
    let function = DefKind::Function(MemberId::new(facade, 0));
    assert!(result.path_resolutions.get(top) == Some(&DefId::new(function)));
}

/// Another body of the file than the one that the tests walk.
fn body_calling_member<'db>(db: &'db dyn Db, file: SourceFile) -> FunctionLoc<'db> {
    let first = body_calling(db, file, "first");
    *vlie_hir_queries::file_functions(db, file)
        .iter()
        .find(|function| **function != first)
        .expect("another body")
}

/// The functions that an unresolved call may have meant, in the order they
/// were found and each once. A property or a local that the name also has isn't
/// called, so it is none of them.
#[test]
fn only_what_can_be_called_is_a_candidate() {
    let (db, file) = kotlin(SOURCE);
    let class = class_id(&*db, file, "Box");
    let of_class = |member_index| ResolvedName::Member {
        owner: class,
        member_index,
    };
    let mut ctx = context(&*db, file, 0);
    let (many, none) = (call_of(&ctx, "first"), call_of(&ctx, "second"));
    let function = ResolvedName::TopLevelFn {
        file: file.file_id(&*db),
        item_index: 0,
    };
    let parameter = ResolvedName::Local(local(&*db, ctx.func, "p"));
    let found = vec![
        of_class(2),
        parameter.clone(),
        of_class(1),
        function.clone(),
        of_class(2),
        ResolvedName::Extension {
            receiver: class,
            member_index: 2,
        },
        of_class(0),
        of_class(9),
        function,
    ];
    ctx.in_progress.call_candidates.insert(many, found);
    ctx.in_progress
        .call_candidates
        .insert(none, vec![parameter, of_class(1)]);
    let result = finished(ctx);
    let candidates: Vec<_> = result
        .call_candidates(many)
        .iter()
        .map(|found| shown(Some(*found)))
        .collect();
    assert_eq!(
        candidates,
        ["function 2", "function 0", "constructor 0", "function 9"]
    );
    assert!(result.call_candidates(none).is_empty());
}

/// A call with no candidate at all leaves no entry behind.
#[test]
fn a_call_without_a_candidate_has_no_entry() {
    let (db, file) = kotlin(SOURCE);
    let mut ctx = context(&*db, file, 0);
    let call = call_of(&ctx, "first");
    ctx.in_progress
        .call_candidates
        .insert(call, vec![ResolvedName::Error]);
    assert!(!finished(ctx).has_extras());
}

/// An expression calls its operator, then the `invoke` of the value it reads,
/// then what its delegate takes. The expressions stand in the order of the
/// body.
#[test]
fn the_operators_of_an_expression_stand_in_the_order_they_run() {
    let (db, file) = kotlin(SOURCE);
    let class = class_id(&*db, file, "Box");
    let mut ctx = context(&*db, file, 0);
    let exprs = ["first", "second", "third"].map(|name| call_of(&ctx, name));
    let [first, second, third] = exprs;
    ctx.delegate_operators
        .insert(second, vec![(class, 13), (class, 12)]);
    ctx.delegate_operators.insert(first, vec![(class, 15)]);
    ctx.invoked_operators.insert(second, (class, 11));
    ctx.invoked_operators.insert(third, (class, 14));
    ctx.operator_resolutions.insert(second, (class, 10));
    let result = finished(ctx);
    let of = |expr| -> Vec<String> {
        result
            .operator_resolutions_of(expr)
            .map(|found| shown(Some(*found)))
            .collect()
    };
    let of_second = ["function 10", "function 11", "function 13", "function 12"];
    assert_eq!(of(first), ["function 15"]);
    assert_eq!(of(second), of_second);
    assert_eq!(of(third), ["function 14"]);
    let order: Vec<_> = result
        .operator_resolutions()
        .iter()
        .map(|(expr, _)| *expr)
        .collect();
    assert_eq!(order, [first, second, second, second, second, third]);
}

/// Calling a local calls its value, of the body that declares the local.
#[test]
fn a_called_local_is_named_with_its_body() {
    let (db, file) = kotlin(SOURCE);
    let mut ctx = context(&*db, file, 0);
    let call = call_of(&ctx, "first");
    let owner = body_calling_member(&*db, file);
    let binding = local(&*db, ctx.func, "p");
    ctx.value_callees.insert(call, (owner, binding));
    let result = finished(ctx);
    let expected = DefId::new(DefKind::Local {
        body_owner: owner,
        binding,
    });
    assert!(result.value_callee(call) == Some(&expected));
}

/// What holds no type and names no member of its own passes as it is, each
/// entry under its own expression.
#[test]
fn the_other_facts_of_the_walk_are_published_as_they_are() {
    let (db, file) = kotlin(SOURCE);
    let class = class_id(&*db, file, "Box");
    let mut ctx = context(&*db, file, 0);
    let (first, second) = (call_of(&ctx, "first"), call_of(&ctx, "second"));
    let argument = at(&ctx, "p");
    let binding = local(&*db, ctx.func, "p");
    let read = ImplicitReturnRead {
        function: ctx.func,
        smart_cast: true,
    };
    let sources = SchemaSources {
        schema: class,
        columns: Box::new([SchemaColumnSource::Expression(argument)]),
    };
    ctx.in_progress
        .schema_sources
        .insert(first, sources.clone());
    ctx.in_progress
        .contextual_integer_types
        .insert(argument, int(&*db));
    ctx.in_progress
        .type_names
        .insert(first, TypeName::Type(class));
    ctx.in_progress
        .type_names
        .insert(second, TypeName::ClassLiteral(class));
    ctx.in_progress.self_recursive_calls.insert(first);
    ctx.in_progress.anonymous_creation_throws.insert(0, None);
    ctx.in_progress
        .anonymous_creation_throws
        .insert(1, Some(Box::new([class])));
    ctx.final_bindings.insert(binding);
    ctx.serializable_functions.extend([second, first]);
    ctx.smart_casts.extend([second, argument]);
    ctx.implicit_return_calls.insert(first, read);
    ctx.compound_assign_operators
        .insert(first, CompoundAssignOperator::Assign);
    ctx.compound_assign_operators
        .insert(second, CompoundAssignOperator::Value);
    ctx.java_property_calls.insert(second);
    let result = finished(ctx);

    assert_eq!(result.schema_sources(first), Some(&sources));
    assert_eq!(result.schema_sources(second), None);
    assert_eq!(result.contextual_integer_type(argument), Some(int(&*db)));
    assert_eq!(result.contextual_integer_type(first), None);
    assert_eq!(result.type_name(first), Some(TypeName::Type(class)));
    assert_eq!(
        result.type_name(second),
        Some(TypeName::ClassLiteral(class))
    );
    assert!(result.is_self_recursive_call(first) && !result.is_self_recursive_call(second));
    assert_eq!(result.anonymous_creation_throws(0), Some(None));
    assert_eq!(
        result.anonymous_creation_throws(1),
        Some(Some(&[class][..]))
    );
    assert_eq!(result.anonymous_creation_throws(2), None);
    assert!(result.is_final_binding(binding));
    assert_eq!(result.serializable_functions(), [first, second]);
    let smart_casts = result.smart_casts();
    assert!(smart_casts.contains(&argument) && smart_casts.contains(&second));
    assert_eq!(smart_casts.len(), 2);
    assert!(smart_casts.is_sorted_by_key(|expr| expr.into_raw()));
    let reads: Vec<_> = result.implicit_return_calls().collect();
    assert!(reads == [(first, read)]);
    let operators = [first, second, argument].map(|expr| result.compound_assign_operator(expr));
    let expected = [
        CompoundAssignOperator::Assign,
        CompoundAssignOperator::Value,
    ]
    .map(Some);
    assert_eq!(operators, [expected[0], expected[1], None]);
    assert!(result.calls_java_property(second) && !result.calls_java_property(first));
}

/// The subjects that the caller found captured are marked, and no others.
#[test]
fn a_captured_subject_is_marked() {
    let (db, file) = kotlin(SOURCE);
    let ctx = context(&*db, file, 0);
    let (first, second) = (call_of(&ctx, "first"), call_of(&ctx, "second"));
    let (result, _) = ctx.fixup_with_lowering_facts(
        vec![second],
        |_, _| Vec::new(),
        |_| panic!("lowering facts were not asked for"),
    );
    assert!(result.is_captured_subject(second) && !result.is_captured_subject(first));
}

/// Most bodies record nothing rare, and their results stay small.
#[test]
fn a_walk_without_a_rare_fact_has_none() {
    let (db, file) = kotlin(SOURCE);
    let result = finished(context(&*db, file, 0));
    assert!(!result.has_extras());
    assert!(result == InferenceResult::empty());
}
