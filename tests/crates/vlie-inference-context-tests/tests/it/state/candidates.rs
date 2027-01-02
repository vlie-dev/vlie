// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The candidates of a call: their arity and type parameters, where they come
//! from, and the results they give.

use std::path::Path;
use std::sync::Arc;

use vlie_hir_queries::{FunctionLoc, file_functions};
use vlie_inference_context::InferenceContext;
use vlie_inference_context::state::{
    BodyLoweringFacts, Candidate, CandidateResult, OwnTypeParams, Receiver, TypeArgFit,
};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{ClasspathInput, DeclOrigin, JarEntry, TestDb, TypeId};
use vlie_type_model::{PrimitiveType, Type};

use super::{class_id, class_type, undeclared};
use crate::hooks::return_types_with;
use crate::support::{context, kotlin};

/// A candidate that takes `arity` values and returns nothing.
fn candidate<'db>(ctx: &InferenceContext<'db>, arity: usize, varargs: bool) -> Candidate<'db> {
    let unit = Type::new_unit(ctx.db);
    Candidate {
        name: ResolvedName::Error,
        method_name: "m".into(),
        type_params: None,
        params: vec![unit; arity],
        kotlin_mapping: None,
        result: CandidateResult::declared(unit),
        varargs,
        polymorphic_signature: false,
        throws: Vec::new(),
        thrown: Vec::new(),
        accessible: true,
        is_abstract: false,
        cls_subst: None,
        type_arg_fit: TypeArgFit::Fits,
        dispatch: None,
        called_on: None,
        extended: None,
    }
}

/// Runs `check` on the context of an empty Kotlin body.
fn in_body(check: impl for<'db> FnOnce(&InferenceContext<'db>)) {
    let (db, file) = kotlin("class A\nfun f() {}");
    check(&context(db.db(), file, 0));
}

/// JLS 15.12.2.1: a variable-arity method takes any count from its fixed
/// arity up, any other exactly its own.
#[test]
fn a_call_reaches_a_method_by_the_number_of_its_arguments() {
    in_body(|ctx| {
        // (parameters, variable arity, fixed arity, argument counts of 0..=4)
        for (arity, varargs, fixed, takes) in [
            (0, false, 0, [true, false, false, false, false]),
            (2, false, 2, [false, false, true, false, false]),
            (1, true, 0, [true; 5]),
            (3, true, 2, [false, false, true, true, true]),
        ] {
            let candidate = candidate(ctx, arity, varargs);
            assert_eq!(candidate.fixed_arity(), fixed, "{arity} {varargs}");
            let taken = [0, 1, 2, 3, 4].map(|count| candidate.takes_arity(count));
            assert_eq!(taken, takes, "{arity} {varargs}");
        }
    });
}

/// A method that lost its parameters to an error still takes a call.
#[test]
fn a_variable_arity_method_without_parameters_has_no_fixed_arity() {
    in_body(|ctx| {
        let broken = candidate(ctx, 0, true);
        assert_eq!(broken.fixed_arity(), 0);
        assert!(broken.takes_arity(0));
        assert!(broken.takes_arity(2));
    });
}

#[test]
fn a_candidate_is_generic_by_the_type_parameters_of_its_own() {
    in_body(|ctx| {
        let mut candidate = candidate(ctx, 1, false);
        assert!(!candidate.is_generic());
        assert_eq!(candidate.own_type_params(), None);
        let owner = class_id(ctx, "", "A");
        candidate.type_params = Some(OwnTypeParams {
            owner,
            names: Box::new(["T".into(), "U".into()]),
            bounds: vec![Vec::new(), Vec::new()],
            rigid_params: None,
        });
        assert!(candidate.is_generic());
        assert_eq!(candidate.own_type_params(), Some((owner, 2)));
    });
}

#[test]
fn written_type_arguments_fit_by_their_count_and_their_bounds() {
    in_body(|ctx| {
        for (fit, fits) in [
            (TypeArgFit::Fits, true),
            (TypeArgFit::OutsideBounds, false),
            (TypeArgFit::WrongCount, false),
        ] {
            let mut candidate = candidate(ctx, 1, false);
            candidate.type_arg_fit = fit;
            assert_eq!(candidate.type_args_fit(), fits, "{fit:?}");
        }
    });
}

/// `name` as a candidate, and what it says of its origin: whether it is in a
/// class file, and whether its signature there is only the erased one.
fn origin<'db>(ctx: &InferenceContext<'db>, name: ResolvedName<'db>) -> (bool, bool) {
    let mut candidate = candidate(ctx, 0, false);
    candidate.name = name;
    (
        candidate.declared_in_class_file(ctx),
        candidate.has_erased_generic_signature(ctx),
    )
}

/// The member at `member_index` of `owner`, called on it and as an extension.
fn member_names<'db>(owner: TypeId<'db>, member_index: u32) -> [ResolvedName<'db>; 2] {
    [
        ResolvedName::Member {
            owner,
            member_index,
        },
        ResolvedName::Extension {
            receiver: owner,
            member_index,
        },
    ]
}

#[test]
fn a_candidate_declared_in_source_is_in_no_class_file() {
    in_body(|ctx| {
        let owner = class_id(ctx, "", "A");
        let missing = undeclared(ctx, DeclOrigin::Error, "Missing");
        let names = member_names(owner, 0)
            .into_iter()
            .chain(member_names(missing, 0))
            .chain([
                ResolvedName::Type(owner),
                ResolvedName::Error,
                ResolvedName::TopLevelFn {
                    file: ctx.file,
                    item_index: 1,
                },
                // A class of a library names no member.
                ResolvedName::Type(undeclared(ctx, DeclOrigin::Bytecode, "Library")),
            ]);
        for name in names {
            assert_eq!(origin(ctx, name.clone()), (false, false), "{name:?}");
        }
    });
}

/// A workspace whose classpath holds a Java and a Kotlin library.
fn with_libraries() -> (TestDb, vlie_salsa::SourceFile) {
    let (mut db, file) = kotlin("fun f() {}");
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-binary-library-tests/tests/fixtures");
    let jars = [
        ("java-fixtures.jar", [1; 16]),
        ("kotlin-member-signatures.jar", [2; 16]),
    ]
    .map(|(name, hash)| JarEntry::new(fixtures.join(name), hash));
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars));
    db.db_mut().set_classpath(classpath);
    (db, file)
}

/// Kotlin metadata gives the declared types that a JVM signature erases. Only
/// a function has all of them: a constructor declares no result, and a Java
/// method has no metadata.
#[test]
fn a_library_candidate_lacks_its_declared_types_without_kotlin_metadata() {
    let (db, file) = with_libraries();
    let ctx = context(db.db(), file, 0);
    for (package, class, member, erased) in [
        ("lib", "Base", "byClass", false),
        ("lib", "Base", "putNumbers", false),
        ("lib", "Box", "each", false),
        ("lib", "Near", "<init>", true),
        ("com.example", "Animal", "getName", true),
    ] {
        let owner = class_id(&ctx, package, class);
        let index = ctx
            .type_decl(owner)
            .members(ctx.db)
            .iter()
            .position(|declared| declared.name.as_str() == member)
            .expect("the member");
        for name in member_names(owner, u32::try_from(index).expect("a small index")) {
            assert_eq!(origin(&ctx, name), (true, erased), "{class}.{member}");
        }
    }
}

#[test]
fn a_library_class_missing_from_the_classpath_has_no_declared_types() {
    in_body(|ctx| {
        let owner = undeclared(ctx, DeclOrigin::Bytecode, "Gone");
        for name in member_names(owner, 0) {
            assert_eq!(origin(ctx, name), (true, true));
        }
    });
}

#[test]
fn a_written_receiver_is_the_one_searched() {
    in_body(|ctx| {
        let ty = class_type(ctx, class_id(ctx, "", "A"));
        let receiver = Receiver::written(ty);
        assert_eq!(receiver.ty, ty);
        assert_eq!(receiver.whole, ty);
        assert_eq!(receiver.written, Some(ty));
    });
}

/// The functions whose omitted return types the body of `ctx` read.
fn reads<'db>(ctx: InferenceContext<'db>) -> Vec<FunctionLoc<'db>> {
    let (result, _) = ctx.fixup_with_lowering_facts(
        Vec::new(),
        |_, _| Vec::new(),
        |_| BodyLoweringFacts::empty(),
    );
    result.implicit_returns_read().to_vec()
}

/// Comparing overloads must not make this body depend on the result of one
/// it doesn't choose.
#[test]
fn an_inferred_result_is_read_only_once_it_is_used() {
    return_types_with(
        |db, _| Some(Type::new_primitive(db, PrimitiveType::Int)),
        |db, _, _| Type::new_primitive(db, PrimitiveType::Long),
    );
    let (db, file) = kotlin("fun f() {}\nfun g() = 1");
    let callee = file_functions(db.db(), file)[1];
    let long = Type::new_primitive(db.db(), PrimitiveType::Long);
    let unit = Type::new_unit(db.db());

    let ctx = context(db.db(), file, 0);
    let result = CandidateResult::inferred(&ctx, file, callee);
    assert_eq!(result.ty, long, "as this body sees it");
    assert_eq!(result.implicit_return, Some(callee));
    assert_eq!(result.probe(), long);
    assert_eq!(result.map(|ty| ty).implicit_return, Some(callee));
    assert_eq!(reads(ctx), []);

    let ctx = context(db.db(), file, 0);
    let mapped = CandidateResult::inferred(&ctx, file, callee).map(|ty| {
        assert_eq!(ty, long);
        unit
    });
    assert_eq!(mapped.read(&ctx), unit);
    assert_eq!(reads(ctx), [callee]);
}

#[test]
fn a_declared_result_makes_the_body_depend_on_nothing() {
    let (db, file) = kotlin("fun f() {}\nfun g() = 1");
    let ctx = context(db.db(), file, 0);
    let unit = Type::new_unit(ctx.db);
    let result = CandidateResult::declared(unit);
    assert_eq!(result.implicit_return, None);
    assert_eq!(result.probe(), unit);
    assert_eq!(result.read(&ctx), unit);
    assert_eq!(result.map(|ty| ty).implicit_return, None);
    assert_eq!(reads(ctx), []);
}

/// A body whose own inference fails gives the error type and still counts as
/// read, as its next result may differ.
#[test]
fn a_result_that_cannot_be_inferred_is_the_error_type() {
    return_types_with(|_, _| None, |_, _, ty| ty);
    let (db, file) = kotlin("fun f() {}\nfun g() = h()");
    let ctx = context(db.db(), file, 0);
    let callee = file_functions(db.db(), file)[1];
    let result = CandidateResult::inferred(&ctx, file, callee);
    assert_eq!(result.read(&ctx), Type::new_error(db.db()));
    assert_eq!(reads(ctx), [callee]);
}
