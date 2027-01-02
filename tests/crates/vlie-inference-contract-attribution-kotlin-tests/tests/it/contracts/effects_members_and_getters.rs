// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`vlie_inference_contract_attribution_kotlin::contracts::contract_effects`]
//! on member methods, nested/companion/object types, property getters, `contract` shadowing,
//! and malformed/missing/Java sources.

use vlie_binary_declarations::InvocationKind;
use vlie_declaration_index::{companion_type_id, declared_nested_type_id, source_facade};
use vlie_declaration_types::{ContractCond, ContractEffect, ContractParam, ContractReturn};
use vlie_inference_contract_attribution_kotlin::contracts::{ContractSource, contract_effects};
use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
use vlie_type_model::Nullability;

use crate::common::{
    add_kotlin_stdlib_stubs, applied_ty, context_for, member_index_named, resolve_class,
};
use crate::contracts::{
    add_java_lang_stubs, context_for_class_member, context_for_top_level_named,
    top_level_index_named,
};

#[test]
fn qualified_contract_call_works_without_import_while_shadowing_blocks_unqualified_contract() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (qualified_sf, qualified_file) = db.add_kotlin(
        "package demo\n\
         fun qualifiedCheck(x: Any?): Boolean {\n\
             kotlin.contracts.contract {\n\
                 returns(true) implies (x != null)\n\
             }\n\
             return x != null\n\
         }\n",
    );
    let (aliased_sf, aliased_file) = db.add_kotlin(
        "package demo2\n\
         import kotlin.contracts.contract as c\n\
         fun aliased(x: Any?): Boolean {\n\
             c {\n\
                 returns(true) implies (x != null)\n\
             }\n\
             return x != null\n\
         }\n",
    );
    let (shadowed_fn_sf, shadowed_fn_file) = db.add_kotlin(
        "package demo3\n\
         import kotlin.contracts.*\n\
         fun contract(block: () -> Unit) {}\n\
         fun usesShadowed(x: Any?): Boolean {\n\
             contract {\n\
                 returns(true) implies (x != null)\n\
             }\n\
             return x != null\n\
         }\n",
    );
    let (shadowed_member_sf, _) = db.add_kotlin(
        "package demo4\n\
         import kotlin.contracts.*\n\
         class Holder {\n\
             fun contract(block: () -> Unit) {}\n\
             fun shadowedMethod(x: Any?): Boolean {\n\
                 contract {\n\
                     returns(true) implies (x != null)\n\
                 }\n\
                 return x != null\n\
             }\n\
             fun explicitQualified(x: Any?): Boolean {\n\
                 kotlin.contracts.contract {\n\
                     returns(true) implies (x != null)\n\
                 }\n\
                 return x != null\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for_top_level_named(db.db(), qualified_sf, "qualifiedCheck");

    assert_eq!(
        contract_effects(
            &ctx,
            &ContractSource::TopLevel {
                file: qualified_file,
                item_index: top_level_index_named(db.db(), qualified_sf, "qualifiedCheck"),
            },
        )
        .as_ref(),
        &[ContractEffect::ReturnsImplies {
            outcome: ContractReturn::True,
            conclusion: ContractCond::IsNull {
                param: ContractParam::Value(0),
                negated: true,
            },
        }]
    );

    assert!(
        contract_effects(
            &ctx,
            &ContractSource::TopLevel {
                file: aliased_file,
                item_index: top_level_index_named(db.db(), aliased_sf, "aliased"),
            },
        )
        .is_empty()
    );

    assert!(
        contract_effects(
            &ctx,
            &ContractSource::TopLevel {
                file: shadowed_fn_file,
                item_index: top_level_index_named(db.db(), shadowed_fn_sf, "usesShadowed"),
            },
        )
        .is_empty()
    );

    let holder = resolve_class(db.db(), "demo4", "Holder");
    let shadowed_idx = member_index_named(db.db(), holder, "shadowedMethod");
    let qualified_idx = member_index_named(db.db(), holder, "explicitQualified");
    let holder_ctx =
        context_for_class_member(db.db(), shadowed_member_sf, holder, "shadowedMethod");

    assert!(
        contract_effects(
            &holder_ctx,
            &ContractSource::Member {
                owner: holder,
                member_index: shadowed_idx,
            },
        )
        .is_empty()
    );
    assert_eq!(
        contract_effects(
            &holder_ctx,
            &ContractSource::Member {
                owner: holder,
                member_index: qualified_idx,
            },
        )
        .as_ref(),
        &[ContractEffect::ReturnsImplies {
            outcome: ContractReturn::True,
            conclusion: ContractCond::IsNull {
                param: ContractParam::Value(0),
                negated: true,
            },
        }]
    );
}

#[test]
fn member_and_nested_and_companion_and_object_methods_extract_contracts() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         import kotlin.contracts.*\n\
         open class Base\n\
         class Ready : Base()\n\
         class Outer : Base() {\n\
             fun isReady(): Boolean {\n\
                 contract {\n\
                     returns(true) implies (this@Outer is Ready)\n\
                 }\n\
                 return this is Ready\n\
             }\n\
             fun execute(block: () -> Unit) {\n\
                 contract {\n\
                     callsInPlace(block, InvocationKind.EXACTLY_ONCE)\n\
                 }\n\
                 block()\n\
             }\n\
             fun exprBody(x: Any?) = x != null\n\
             class Nested {\n\
                 fun runNested(block: () -> Unit) {\n\
                     contract {\n\
                         callsInPlace(block, InvocationKind.AT_LEAST_ONCE)\n\
                     }\n\
                     block()\n\
                 }\n\
             }\n\
             companion object {\n\
                 fun runCompanion(block: () -> Unit) {\n\
                     contract {\n\
                         callsInPlace(block, InvocationKind.AT_MOST_ONCE)\n\
                     }\n\
                 }\n\
             }\n\
         }\n\
         object Singleton {\n\
             fun runSingleton(block: () -> Unit) {\n\
                 contract {\n\
                     callsInPlace(block, InvocationKind.EXACTLY_ONCE)\n\
                 }\n\
                 block()\n\
             }\n\
         }\n\
         interface Spec {\n\
             fun bodyless(block: () -> Unit)\n\
         }\n",
    );
    db.seal_workspace();

    let outer = resolve_class(db.db(), "demo", "Outer");
    let nested = declared_nested_type_id(db.db(), outer, "Nested").expect("Nested");
    let companion = companion_type_id(db.db(), outer).expect("Companion");
    let singleton = resolve_class(db.db(), "demo", "Singleton");
    let spec = resolve_class(db.db(), "demo", "Spec");

    let is_ready_idx = member_index_named(db.db(), outer, "isReady");
    let execute_idx = member_index_named(db.db(), outer, "execute");
    let expr_body_idx = member_index_named(db.db(), outer, "exprBody");
    let nested_idx = member_index_named(db.db(), nested, "runNested");
    let companion_idx = member_index_named(db.db(), companion, "runCompanion");
    let singleton_idx = member_index_named(db.db(), singleton, "runSingleton");
    let bodyless_idx = member_index_named(db.db(), spec, "bodyless");

    let ctx = context_for_class_member(db.db(), sf, outer, "execute");

    let is_ready_effects = contract_effects(
        &ctx,
        &ContractSource::Member {
            owner: outer,
            member_index: is_ready_idx,
        },
    );
    assert_eq!(is_ready_effects.len(), 1);
    assert!(matches!(
        &is_ready_effects[0],
        ContractEffect::ReturnsImplies {
            outcome: ContractReturn::True,
            conclusion: ContractCond::IsType {
                param: ContractParam::Receiver,
                negated: false,
                ..
            },
        }
    ));

    assert_eq!(
        contract_effects(
            &ctx,
            &ContractSource::Member {
                owner: outer,
                member_index: execute_idx,
            },
        )
        .as_ref(),
        &[ContractEffect::CallsInPlace {
            param: ContractParam::Value(0),
            kind: Some(InvocationKind::ExactlyOnce),
        }]
    );

    assert!(
        contract_effects(
            &ctx,
            &ContractSource::Member {
                owner: outer,
                member_index: expr_body_idx,
            },
        )
        .is_empty()
    );

    assert_eq!(
        contract_effects(
            &ctx,
            &ContractSource::Member {
                owner: nested,
                member_index: nested_idx,
            },
        )
        .as_ref(),
        &[ContractEffect::CallsInPlace {
            param: ContractParam::Value(0),
            kind: Some(InvocationKind::AtLeastOnce),
        }]
    );

    assert_eq!(
        contract_effects(
            &ctx,
            &ContractSource::Member {
                owner: companion,
                member_index: companion_idx,
            },
        )
        .as_ref(),
        &[ContractEffect::CallsInPlace {
            param: ContractParam::Value(0),
            kind: Some(InvocationKind::Optional),
        }]
    );

    assert_eq!(
        contract_effects(
            &ctx,
            &ContractSource::Member {
                owner: singleton,
                member_index: singleton_idx,
            },
        )
        .as_ref(),
        &[ContractEffect::CallsInPlace {
            param: ContractParam::Value(0),
            kind: Some(InvocationKind::ExactlyOnce),
        }]
    );

    assert!(
        contract_effects(
            &ctx,
            &ContractSource::Member {
                owner: spec,
                member_index: bodyless_idx,
            },
        )
        .is_empty()
    );
}

#[test]
fn property_getter_contracts_cover_top_level_member_nested_and_non_contract_properties() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         import kotlin.contracts.*\n\
         open class Box\n\
         class FullBox : Box()\n\
         val String?.hasText: Boolean\n\
             get() {\n\
                 contract {\n\
                     returns(true) implies (this@hasText != null)\n\
                 }\n\
                 return this != null && this.length > 0\n\
             }\n\
         val plainProp: Boolean = false\n\
         class Container : Box() {\n\
             val isFull: Boolean\n\
                 get() {\n\
                     contract {\n\
                         returns(true) implies (this@Container is FullBox)\n\
                     }\n\
                     return this is FullBox\n\
                 }\n\
             val String?.extInClass: Boolean\n\
                 get() {\n\
                     contract {\n\
                         returns(false) implies (this@extInClass == null)\n\
                     }\n\
                     return this != null\n\
                 }\n\
             val exprGetter: Boolean get() = true\n\
             fun helper() {}\n\
             class InnerBox : Box() {\n\
                 val ready: Boolean\n\
                     get() {\n\
                         contract {\n\
                             returns(true) implies (this@InnerBox is FullBox)\n\
                         }\n\
                         return false\n\
                     }\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let facade = source_facade(db.db(), sf).expect("facade");
    let container = resolve_class(db.db(), "demo", "Container");
    let inner_box = declared_nested_type_id(db.db(), container, "InnerBox").expect("InnerBox");
    let string_id = resolve_class(db.db(), "kotlin", "String");

    let string_nullable = applied_ty(db.db(), string_id, &[], Nullability::Nullable);
    let container_ty = applied_ty(db.db(), container, &[], Nullability::NotNull);
    let inner_ty = applied_ty(db.db(), inner_box, &[], Nullability::NotNull);

    let helper_idx = member_index_named(db.db(), container, "helper");
    let ctx = context_for_class_member(db.db(), sf, container, "helper");

    let has_text_idx = top_level_index_named(db.db(), sf, "hasText");
    let has_text_source = ContractSource::Getter {
        owner: facade,
        member_index: has_text_idx,
        receiver: string_nullable,
        dispatch: None,
    };
    assert_eq!(
        contract_effects(&ctx, &has_text_source).as_ref(),
        &[ContractEffect::ReturnsImplies {
            outcome: ContractReturn::True,
            conclusion: ContractCond::IsNull {
                param: ContractParam::Receiver,
                negated: true,
            },
        }]
    );

    let plain_idx = top_level_index_named(db.db(), sf, "plainProp");
    assert!(
        contract_effects(
            &ctx,
            &ContractSource::Getter {
                owner: facade,
                member_index: plain_idx,
                receiver: string_nullable,
                dispatch: None,
            },
        )
        .is_empty()
    );

    let is_full_idx = member_index_named(db.db(), container, "isFull");
    let is_full = contract_effects(
        &ctx,
        &ContractSource::Getter {
            owner: container,
            member_index: is_full_idx,
            receiver: container_ty,
            dispatch: Some(container_ty),
        },
    );
    assert_eq!(is_full.len(), 1);
    assert!(matches!(
        &is_full[0],
        ContractEffect::ReturnsImplies {
            outcome: ContractReturn::True,
            conclusion: ContractCond::IsType {
                param: ContractParam::Receiver,
                negated: false,
                ..
            },
        }
    ));

    let ext_idx = member_index_named(db.db(), container, "extInClass");
    assert_eq!(
        contract_effects(
            &ctx,
            &ContractSource::Getter {
                owner: container,
                member_index: ext_idx,
                receiver: string_nullable,
                dispatch: Some(container_ty),
            },
        )
        .as_ref(),
        &[ContractEffect::ReturnsImplies {
            outcome: ContractReturn::False,
            conclusion: ContractCond::IsNull {
                param: ContractParam::Receiver,
                negated: false,
            },
        }]
    );

    let ready_idx = member_index_named(db.db(), inner_box, "ready");
    let ready = contract_effects(
        &ctx,
        &ContractSource::Getter {
            owner: inner_box,
            member_index: ready_idx,
            receiver: inner_ty,
            dispatch: Some(inner_ty),
        },
    );
    assert_eq!(ready.len(), 1);
    assert!(matches!(
        &ready[0],
        ContractEffect::ReturnsImplies {
            outcome: ContractReturn::True,
            conclusion: ContractCond::IsType {
                param: ContractParam::Receiver,
                negated: false,
                ..
            },
        }
    ));

    let expr_getter_idx = member_index_named(db.db(), container, "exprGetter");
    assert!(
        contract_effects(
            &ctx,
            &ContractSource::Getter {
                owner: container,
                member_index: expr_getter_idx,
                receiver: container_ty,
                dispatch: None,
            },
        )
        .is_empty()
    );
    assert!(
        contract_effects(
            &ctx,
            &ContractSource::Getter {
                owner: container,
                member_index: helper_idx,
                receiver: container_ty,
                dispatch: None,
            },
        )
        .is_empty()
    );
}

#[test]
fn non_contract_malformed_java_and_missing_sources_return_empty_and_derive_traits_work() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    let (java_sf, _) = db.add_java(
        "package demo;\n\
         public class JavaHelper {\n\
             public int field;\n\
             public void invoke(Runnable r) { r.run(); }\n\
         }\n",
    );
    let (kt_sf, kt_file) = db.add_kotlin(
        "package demo\n\
         import kotlin.contracts.*\n\
         fun contractNotFirst(x: Any?): Boolean {\n\
             val y = 1\n\
             contract {\n\
                 returns(true) implies (x != null)\n\
             }\n\
             return x != null\n\
         }\n\
         fun contractWithLambdaParam(x: Any?): Boolean {\n\
             contract { b ->\n\
                 returns(true) implies (x != null)\n\
             }\n\
             return x != null\n\
         }\n\
         fun exprBodyTopLevel(x: Any?) = x != null\n\
         fun emptyBody() {}\n\
         fun malformedEffects(f: () -> Unit) {\n\
             contract {\n\
                 callsInPlace(f, InvocationKind.EXACTLY_ONCE, InvocationKind.UNKNOWN)\n\
                 callsInPlace(lambda = f, lambda = f)\n\
                 callsInPlace(unknownArg = f)\n\
                 callsInPlace(f, 123)\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for_top_level_named(db.db(), kt_sf, "emptyBody");
    let java_cls = resolve_class(db.db(), "demo", "JavaHelper");
    let invoke_idx = member_index_named(db.db(), java_cls, "invoke");
    let field_idx = member_index_named(db.db(), java_cls, "field");
    let java_ty = applied_ty(db.db(), java_cls, &[], Nullability::NotNull);

    for fn_name in [
        "contractNotFirst",
        "contractWithLambdaParam",
        "exprBodyTopLevel",
        "emptyBody",
        "malformedEffects",
    ] {
        let idx = top_level_index_named(db.db(), kt_sf, fn_name);
        assert!(
            contract_effects(
                &ctx,
                &ContractSource::TopLevel {
                    file: kt_file,
                    item_index: idx,
                },
            )
            .is_empty(),
            "expected empty effects for `{fn_name}`"
        );
    }

    assert!(
        contract_effects(
            &ctx,
            &ContractSource::TopLevel {
                file: kt_file,
                item_index: 999,
            },
        )
        .is_empty()
    );
    assert!(
        contract_effects(
            &ctx,
            &ContractSource::TopLevel {
                file: vlie_core::FileId::new(9999),
                item_index: 0,
            },
        )
        .is_empty()
    );

    assert!(
        contract_effects(
            &ctx,
            &ContractSource::Member {
                owner: java_cls,
                member_index: invoke_idx,
            },
        )
        .is_empty()
    );
    assert!(
        contract_effects(
            &ctx,
            &ContractSource::Getter {
                owner: java_cls,
                member_index: field_idx,
                receiver: java_ty,
                dispatch: None,
            },
        )
        .is_empty()
    );

    let missing_owner = TypeId::new(
        db.db(),
        DeclOrigin::Error,
        FqName::from_segments("missing", &["Ghost"]),
    );
    assert!(
        contract_effects(
            &ctx,
            &ContractSource::Member {
                owner: missing_owner,
                member_index: 0,
            },
        )
        .is_empty()
    );
    assert!(
        contract_effects(
            &ctx,
            &ContractSource::Getter {
                owner: missing_owner,
                member_index: 0,
                receiver: java_ty,
                dispatch: None,
            },
        )
        .is_empty()
    );

    let java_ctx = context_for(db.db(), java_sf, 0, invoke_idx);
    assert!(
        contract_effects(
            &java_ctx,
            &ContractSource::Member {
                owner: java_cls,
                member_index: invoke_idx,
            },
        )
        .is_empty()
    );

    let s1 = ContractSource::TopLevel {
        file: kt_file,
        item_index: 0,
    };
    let s2 = s1;
    assert_eq!(s1, s2);
    assert!(!format!("{s1:?}").is_empty());
    let m1 = ContractSource::Member {
        owner: java_cls,
        member_index: invoke_idx,
    };
    assert_ne!(s1, m1);
}
