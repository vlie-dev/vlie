// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin result attribution given class-file signatures from the declaration port.

use std::{path::Path, sync::Arc};

use vlie_core::ContentHash;
use vlie_inference_call_completion::call_result_completion::resolve_generic_method;
use vlie_inference_context::{
    InferenceContext,
    state::{Applicability, Candidate, Receiver, Site},
};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{ClasspathInput, JarEntry, TestDb, TypeId};
use vlie_test_mocks::{InferenceWalk, inference::context_for_function};
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::setup::{call, class, seed};

fn with_fixture(jar_name: &str, code: &str, test: impl for<'a> FnOnce(&mut InferenceContext<'a>)) {
    // Use the immutable repository fixture to provide declaration metadata;
    // no compiler, external project, or real expression walker participates.
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures")
        .join(jar_name);
    let bytes = std::fs::read(&path).expect("checked-in class-file fixture");
    let hash = ContentHash::of_bytes(&bytes);
    let entry = JarEntry::new(path, *hash.as_bytes());
    let mut db = TestDb::new();
    let (sf, _) = db.add_kotlin(code);
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class Exception extends Object {}");
    db.add_java("package java.io; public class IOException extends java.lang.Exception {}");
    let classpath = ClasspathInput::new(db.db(), Arc::from([entry]));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let database = db.db();
    let tree = vlie_item_tree::queries::item_tree(database, sf);
    let function = vlie_hir_queries::file_functions(database, sf)
        .into_iter()
        .find(|f| {
            f.function_item(database, tree)
                .is_some_and(|item| item.name.as_str() == "test")
        })
        .expect("test function");
    let mut ctx = context_for_function(database, sf, function);
    test(&mut ctx);
}

fn binary_id<'db>(ctx: &InferenceContext<'db>, package: &str, name: &str) -> TypeId<'db> {
    vlie_declaration_index::classpath_type_id(ctx.db, package, name).expect("fixture class")
}

fn candidate<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    name: &str,
    argument: Type<'db>,
) -> Candidate<'db> {
    let member_index = ctx
        .type_decl(owner)
        .members(ctx.db)
        .iter()
        .find(|member| member.name.as_str() == name)
        .expect("fixture member")
        .member_index;
    let receiver = Type::new(
        ctx.db,
        TypeKind::Applied {
            base: owner,
            args: Box::new([TypeArg::Invariant(argument)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let name = ResolvedName::Member {
        owner,
        member_index,
    };
    Candidate::of(ctx, &name, Site::Receiver(Receiver::written(receiver)))
        .expect("binary member candidate")
}

#[test]
fn erased_java_signature_keeps_uninformed_recovery_without_kotlin_inference_report() {
    with_fixture(
        "java-fixtures.jar",
        "class A; fun test(box: com.example.Box<A>) = box.run()",
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let owner = binary_id(ctx, "com.example", "Box");
            let selected = candidate(ctx, owner, "run", a);
            assert!(selected.declared_in_class_file(ctx));
            assert!(selected.has_erased_generic_signature(ctx));
            assert!(selected.params.is_empty());
            assert!(selected.is_generic());
            ctx.record_lowering_facts = true;
            let unit = ctx.unit_type();
            let result = resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &selected,
                &[],
                &args,
                &[],
                Applicability::Applies,
            );
            assert_eq!(result, Some(InferTy::Resolved(unit)));
            assert!(!ctx.pcla.committed(expr));
            assert!(!ctx.kotlin_invocations.contains_key(&expr));
            assert!(!ctx.kotlin_nested_no_information.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn complete_metadata_signature_reports_and_records_generic_instantiation() {
    with_fixture(
        "kotlin-member-signatures.jar",
        "class A; fun test(b: lib.Base<A>, a: A) = b.byClass(a)",
        |ctx| {
            let (expr, args) = call(ctx, "byClass");
            let a = class(ctx, "A");
            let owner = binary_id(ctx, "lib", "Base");
            seed(ctx, args[0], a);
            let selected = candidate(ctx, owner, "byClass", a);
            assert!(selected.declared_in_class_file(ctx));
            assert!(!selected.has_erased_generic_signature(ctx));
            let own = selected.type_params.as_ref().expect("generic metadata");
            assert!(own.bounds.iter().flatten().any(|b| *b == a));
            let tp_owner = own.owner;
            ctx.record_lowering_facts = true;
            let result = resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &selected,
                &[InferTy::Resolved(a)],
                &args,
                &[],
                Applicability::Applies,
            );
            assert_eq!(result, Some(InferTy::Resolved(ctx.unit_type())));
            assert_eq!(ctx.in_progress.method_type_args[&expr], (tp_owner, vec![a]));
            assert_eq!(ctx.kotlin_invocations[&expr].member.0, owner);
            assert_eq!(ctx.call_arg_targets[&expr], vec![(args[0], a)]);
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn incomplete_metadata_bound_retains_solution_without_lowering_invocation_fact() {
    with_fixture(
        "kotlin-member-signatures.jar",
        "class A; fun test(b: lib.Base<Unresolved>, a: A) = b.byClass(a)",
        |ctx| {
            let (expr, args) = call(ctx, "byClass");
            let a = class(ctx, "A");
            let owner = binary_id(ctx, "lib", "Base");
            let missing = Type::new_error(ctx.db);
            let selected = candidate(ctx, owner, "byClass", missing);
            seed(ctx, args[0], a);
            assert!(selected.declared_in_class_file(ctx));
            assert!(!selected.has_erased_generic_signature(ctx));
            let own = selected.type_params.as_ref().expect("generic metadata");
            assert!(own.bounds.iter().flatten().any(|b| b.has_error(ctx.db)));
            let tp_owner = own.owner;
            ctx.record_lowering_facts = true;
            let result = resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &selected,
                &[InferTy::Resolved(a)],
                &args,
                &[],
                Applicability::Applies,
            );
            assert_eq!(result, Some(InferTy::Resolved(ctx.unit_type())));
            assert_eq!(ctx.in_progress.method_type_args[&expr], (tp_owner, vec![a]));
            assert!(!ctx.kotlin_invocations.contains_key(&expr));
            assert!(!ctx.call_arg_targets.contains_key(&expr));
            assert!(!ctx.pcla.committed(expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}
