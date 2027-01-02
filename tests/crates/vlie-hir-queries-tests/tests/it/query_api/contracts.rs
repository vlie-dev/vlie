// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_binary_declarations::InvocationKind;
use vlie_declaration_types::{ContractCond, ContractEffect, ContractParam, ContractReturn};
use vlie_item_tree::TypeRef;
use vlie_salsa::{BodyOwner, TestDb};

use vlie_hir_queries::function_contract;

fn effects_of(source: &str) -> Vec<ContractEffect> {
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let db = db.db();
    let func = vlie_hir_queries::file_functions(db, file)[0];
    function_contract(db, func).to_vec()
}

#[test]
fn reads_returns_implies_and_calls_in_place_from_source() {
    let source = "\
import kotlin.contracts.*

class Foo

@OptIn(ExperimentalContracts::class)
fun checkAll(x: Any?, cond: Boolean, block: () -> Unit): Boolean {
    contract {
        returns() implies (x is Foo && cond)
        returns(true) implies (x != null)
        returnsNotNull() implies (x !is String)
        callsInPlace(block, InvocationKind.EXACTLY_ONCE)
    }
    block()
    return x != null
}";
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let db = db.db();
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let func = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .find(|f| {
            f.function_item(db, tree)
                .is_some_and(|item| item.name.as_str() == "checkAll")
        })
        .expect("checkAll function");
    let effects = function_contract(db, func);
    assert_eq!(effects.len(), 4);
    assert!(matches!(
        &effects[0],
        ContractEffect::ReturnsImplies {
            outcome: ContractReturn::Normal,
            conclusion: ContractCond::And(ops),
        } if matches!(
            &ops[..],
            [
                ContractCond::IsType {
                    param: ContractParam::Value(0),
                    target_type,
                    negated: false,
                },
                ContractCond::BoolParam(ContractParam::Value(1)),
            ] if matches!(target_type.as_ref(), TypeRef::Named { name, .. } if name.as_str() == "Foo")
        )
    ));
    assert_eq!(
        effects[1],
        ContractEffect::ReturnsImplies {
            outcome: ContractReturn::True,
            conclusion: ContractCond::IsNull {
                param: ContractParam::Value(0),
                negated: true,
            },
        }
    );
    assert!(matches!(
        &effects[2],
        ContractEffect::ReturnsImplies {
            outcome: ContractReturn::NotNull,
            conclusion: ContractCond::IsType {
                param: ContractParam::Value(0),
                negated: true,
                ..
            },
        }
    ));
    assert_eq!(
        effects[3],
        ContractEffect::CallsInPlace {
            param: ContractParam::Value(2),
            kind: Some(InvocationKind::ExactlyOnce),
        }
    );
}

#[test]
fn reads_receiver_contract_and_qualified_contract_call() {
    let source = "\
fun CharSequence?.isNotNull(): Boolean {
    kotlin.contracts.contract {
        returns(true) implies (this@isNotNull != null)
    }
    return this != null
}";
    let effects = effects_of(source);
    assert_eq!(
        effects,
        vec![ContractEffect::ReturnsImplies {
            outcome: ContractReturn::True,
            conclusion: ContractCond::IsNull {
                param: ContractParam::Receiver,
                negated: true,
            },
        }]
    );
}

#[test]
fn ignores_non_first_statement_and_unimported_contract() {
    let non_first = "\
import kotlin.contracts.*
fun f(x: Any?) {
    val a = 1
    contract { returns() implies (x != null) }
}";
    assert!(effects_of(non_first).is_empty());

    let unimported = "\
fun contract(block: () -> Unit) {}
fun f(x: Any?) {
    contract { returns() implies (x != null) }
}";
    assert!(effects_of(unimported).is_empty());

    let aliased = "\
import kotlin.contracts.contract as c
fun f(x: Any?) {
    c { returns() implies (x != null) }
}";
    assert!(effects_of(aliased).is_empty());
}

#[test]
fn reads_returns_null_and_class_member_this_contract() {
    let source = "\
import kotlin.contracts.*
open class Base {
    fun isSub(): Boolean {
        contract { returns(true) implies (this@Base is Sub) }
        return this is Sub
    }
    fun nullWhenSub(x: Any?): Int? {
        contract { returns(null) implies (x is Sub) }
        return if (x is Sub) null else 1
    }
}
class Sub : Base()";
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let db = db.db();
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let find = |name: &str| {
        vlie_hir_queries::file_functions(db, file)
            .into_iter()
            .find(|f| {
                f.function_item(db, tree)
                    .is_some_and(|item| item.name.as_str() == name)
            })
            .expect(name)
    };
    assert!(matches!(
        &*function_contract(db, find("isSub")),
        [ContractEffect::ReturnsImplies {
            outcome: ContractReturn::True,
            conclusion: ContractCond::IsType {
                param: ContractParam::Receiver,
                negated: false,
                ..
            },
        }]
    ));
    assert!(matches!(
        &*function_contract(db, find("nullWhenSub")),
        [ContractEffect::ReturnsImplies {
            outcome: ContractReturn::Null,
            conclusion: ContractCond::IsType {
                param: ContractParam::Value(0),
                negated: false,
                ..
            },
        }]
    ));
}

#[test]
fn body_edit_outside_contract_preserves_effects_and_contract_edit_updates_them() {
    let before = "\
import kotlin.contracts.*
fun f(x: Any?) {
    contract { returns() implies (x != null) }
    if (x == null) throw IllegalArgumentException()
}";
    let (mut db, file) = TestDb::single_kotlin(before);
    db.seal_workspace();
    let first = {
        let func = vlie_hir_queries::file_functions(db.db(), file)[0];
        function_contract(db.db(), func)
    };
    assert_eq!(
        &*first,
        &[ContractEffect::ReturnsImplies {
            outcome: ContractReturn::Normal,
            conclusion: ContractCond::IsNull {
                param: ContractParam::Value(0),
                negated: true,
            },
        }]
    );

    let body_edited = "\
import kotlin.contracts.*
fun f(x: Any?) {
    contract { returns() implies (x != null) }
    if (x == null) error(\"null\")
}";
    db.set_file_text(file, body_edited);
    let after_body_edit = {
        let func = vlie_hir_queries::file_functions(db.db(), file)[0];
        function_contract(db.db(), func)
    };
    assert_eq!(first, after_body_edit);

    let contract_edited = "\
import kotlin.contracts.*
fun f(x: Any?) {
    contract { returns() implies (x is String) }
    if (x !is String) error(\"not string\")
}";
    db.set_file_text(file, contract_edited);
    let after_contract_edit = {
        let func = vlie_hir_queries::file_functions(db.db(), file)[0];
        function_contract(db.db(), func)
    };
    assert_ne!(first, after_contract_edit);
    assert!(matches!(
        &after_contract_edit[..],
        [ContractEffect::ReturnsImplies {
            outcome: ContractReturn::Normal,
            conclusion: ContractCond::IsType {
                param: ContractParam::Value(0),
                negated: false,
                ..
            },
        }]
    ));
}
#[test]
fn getter_body_edit_preserves_effects_and_contract_edit_updates_them() {
    let before = "import kotlin.contracts.*
val Any.isText: Boolean
    get() {
        contract { returns(true) implies (this@isText is String) }
        return this is String
    }";
    let (mut db, file) = TestDb::single_kotlin(before);
    db.seal_workspace();
    let effects = |db: &dyn vlie_salsa::Db| {
        let getter = vlie_hir_queries::file_functions(db, file)
            .into_iter()
            .find(|f| matches!(f.owner(db), BodyOwner::Accessor { setter: false, .. }))
            .expect("getter");
        function_contract(db, getter)
    };
    let first = effects(db.db());
    assert!(matches!(
        &*first,
        [ContractEffect::ReturnsImplies {
            outcome: ContractReturn::True,
            ..
        }]
    ));
    let body_edited = before.replace("return this is String", "return (this is String)");
    db.set_file_text(file, &body_edited);
    assert_eq!(first, effects(db.db()));
    let contract_edited = body_edited.replace("returns(true)", "returns(false)");
    db.set_file_text(file, &contract_edited);
    assert!(matches!(
        &*effects(db.db()),
        [ContractEffect::ReturnsImplies {
            outcome: ContractReturn::False,
            ..
        }]
    ));
}

#[test]
fn contract_with_newline_in_kotlin_contracts_qualifier_decodes() {
    let source = "\
fun check(x: Any?) {
    kotlin
        .contracts
        .contract {
            returns() implies (x != null)
        }
    if (x == null) throw IllegalArgumentException()
}";
    let expected = vec![ContractEffect::ReturnsImplies {
        outcome: ContractReturn::Normal,
        conclusion: ContractCond::IsNull {
            param: ContractParam::Value(0),
            negated: true,
        },
    }];
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let db = db.db();
    let func = vlie_hir_queries::file_functions(db, file)[0];
    assert_eq!(function_contract(db, func).to_vec(), expected);
    let all = vlie_hir_queries::file_contracts(db, file);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].to_vec(), expected);
}

#[test]
fn unrelated_contract_words_do_not_start_body_lowering() {
    let log = crate::query_log::QueryLog::default();
    let mut fixture = log.database();
    let (file, _) = fixture.add_kotlin("// contract\nfun f() { val contract = 1 }");
    fixture.seal_workspace();
    log.start();
    assert!(vlie_hir_queries::file_contracts(fixture.db(), file).is_empty());
    assert_eq!(log.executions("function_body"), 0);
    assert_eq!(log.executions("full_cst"), 0);
}

#[test]
fn file_contracts_follow_declaration_order_not_inner_body_order() {
    let source = "\
import kotlin.contracts.*
fun first(x: Any?) { contract { returns() implies (x != null) } }
class C {
    fun second(x: Any?) { contract { returns() implies (x == null) } }
    fun noContract() { fun inner(x: Any?) { contract { returns() implies (x != null) } } }
}
";
    let (mut fixture, file) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let contracts = vlie_hir_queries::file_contracts(fixture.db(), file);
    assert_eq!(contracts.len(), 3);
    assert_eq!(contracts[0].len(), 1);
    assert_eq!(contracts[1].len(), 1);
    assert_ne!(contracts[0], contracts[1]);
    assert!(contracts[2].is_empty());
}

#[test]
fn contract_condition_depth_limit_keeps_smaller_conditions() {
    let run = |depth: usize| {
        let condition = format!("{}x == null{}", "!(".repeat(depth), ")".repeat(depth));
        let source = format!(
            "import kotlin.contracts.*\nfun f(x: Any?) {{ contract {{ returns() implies ({condition}) }} }}"
        );
        effects_of(&source)
    };
    assert_eq!(run(63).len(), 1);
    assert!(run(64).is_empty());
}

#[test]
fn invocation_bounds_and_named_arguments_decode_independently() {
    let source = "\
import kotlin.contracts.*
import kotlin.contracts.InvocationKind.*
fun f(block: () -> Unit) {
    contract {
        callsInPlace(block)
        callsInPlace(kind = AT_LEAST_ONCE, lambda = block)
        this.callsInPlace(block, kind = InvocationKind.AT_MOST_ONCE)
        callsInPlace(lambda = block, kind = UNKNOWN)
        callsInPlace(block, EXACTLY_ONCE)
    }
}
";
    let expected = [
        None,
        Some(InvocationKind::AtLeastOnce),
        Some(InvocationKind::Optional),
        None,
        Some(InvocationKind::ExactlyOnce),
    ]
    .map(|kind| ContractEffect::CallsInPlace {
        param: ContractParam::Value(0),
        kind,
    });
    assert_eq!(effects_of(source), expected);
}

#[test]
fn malformed_invocation_effects_do_not_hide_a_valid_neighbor() {
    for malformed in [
        "callsInPlace()",
        "callsInPlace(block, EXACTLY_ONCE, UNKNOWN)",
        "callsInPlace(lambda = block, lambda = block)",
        "callsInPlace(kind = EXACTLY_ONCE, kind = AT_LEAST_ONCE)",
        "callsInPlace(other = block)",
        "callsInPlace(kind = EXACTLY_ONCE, UNKNOWN)",
        "callsInPlace(kind = EXACTLY_ONCE)",
        "callsInPlace(block, 1)",
        "callsInPlace(block, NOT_A_KIND)",
        "callsInPlace(1, EXACTLY_ONCE)",
        "other.callsInPlace(block, EXACTLY_ONCE)",
    ] {
        let source = format!(
            "import kotlin.contracts.*\nfun f(block: () -> Unit) {{ contract {{ {malformed}; callsInPlace(block) }} }}"
        );
        assert_eq!(
            effects_of(&source),
            [ContractEffect::CallsInPlace {
                param: ContractParam::Value(0),
                kind: None,
            }],
            "{malformed}"
        );
    }
}

#[test]
fn boolean_conditions_preserve_or_not_and_commuted_null_tests() {
    let source = "\
import kotlin.contracts.*
fun f(x: Any?, a: Boolean, b: Boolean): Boolean? {
    contract {
        this.returns(false) implies (!(null === x) || (a && b))
        returns(null) implies (null !== x)
    }
    return false
}
";
    let expected = [
        ContractEffect::ReturnsImplies {
            outcome: ContractReturn::False,
            conclusion: ContractCond::Or(Box::new([
                ContractCond::Not(Box::new(ContractCond::IsNull {
                    param: ContractParam::Value(0),
                    negated: false,
                })),
                ContractCond::And(Box::new([
                    ContractCond::BoolParam(ContractParam::Value(1)),
                    ContractCond::BoolParam(ContractParam::Value(2)),
                ])),
            ])),
        },
        ContractEffect::ReturnsImplies {
            outcome: ContractReturn::Null,
            conclusion: ContractCond::IsNull {
                param: ContractParam::Value(0),
                negated: true,
            },
        },
    ];
    assert_eq!(effects_of(source), expected);
}

#[test]
fn boolean_method_forms_decode_to_the_same_condition_nodes() {
    let source = "\
import kotlin.contracts.*
fun f(a: Boolean, b: Boolean) {
    contract {
        returns() implies (a.and(b))
        returns() implies (a.or(b))
        returns() implies (a.not())
    }
}
";
    let a = ContractCond::BoolParam(ContractParam::Value(0));
    let b = ContractCond::BoolParam(ContractParam::Value(1));
    let expected = [
        ContractCond::And(Box::new([a.clone(), b.clone()])),
        ContractCond::Or(Box::new([a.clone(), b])),
        ContractCond::Not(Box::new(a)),
    ]
    .map(|conclusion| ContractEffect::ReturnsImplies {
        outcome: ContractReturn::Normal,
        conclusion,
    });
    assert_eq!(effects_of(source), expected);
}

#[test]
fn malformed_return_effects_and_conditions_are_ignored_individually() {
    for malformed in [
        "returns(1) implies cond",
        "returns(cond) implies cond",
        "returns(true, false) implies cond",
        "returnsNotNull(false) implies cond",
        "other.returns() implies cond",
        "unknown() implies cond",
        "cond implies cond",
        "implies(cond)",
        "returns().implies(cond, other)",
        "returns() implies (x == y)",
        "returns() implies (cond.xor(other))",
        "returns() implies (cond.not(other))",
        "returns() implies this",
        "returns() implies this@NotTheFunction",
        "returns() implies 1",
        "cond",
        "val tmp = true",
    ] {
        let source = format!(
            "import kotlin.contracts.*\nfun f(cond: Boolean, other: Boolean, x: Any?, y: Any?) {{ contract {{ {malformed}; returns() implies cond }} }}"
        );
        assert_eq!(
            effects_of(&source),
            [ContractEffect::ReturnsImplies {
                outcome: ContractReturn::Normal,
                conclusion: ContractCond::BoolParam(ContractParam::Value(0)),
            }],
            "{malformed}"
        );
    }
}

#[test]
fn function_contract_requires_an_unshadowed_leading_lambda_without_parameters() {
    for body in [
        "{}",
        "{ 1 }",
        "{ contract() }",
        "{ contract(1) }",
        "{ contract { p -> returns() implies cond } }",
        "{ contract(1, 2) { returns() implies cond } }",
        "{ other.contract { returns() implies cond } }",
        "{ x.y.kotlin.contracts.contract { returns() implies cond } }",
        "{ getBuilder().contract { returns() implies cond } }",
        "{ return; contract { returns() implies cond } }",
        "= contract { returns() implies cond }",
    ] {
        let source = format!("import kotlin.contracts.*\nfun f(cond: Boolean) {body}");
        assert!(effects_of(&source).is_empty(), "{body}");
    }
    let shadowed = "import kotlin.contracts.*\nfun f(contract: (() -> Unit) -> Unit, cond: Boolean) { contract { returns() implies cond } }";
    assert!(effects_of(shadowed).is_empty());
}

#[test]
fn file_contracts_include_explicit_getters_and_skip_expression_functions() {
    let source = "\
import kotlin.contracts.*
val Any.top: Boolean
 get() { contract { returns(true) implies (this@top is String) }; return false }
fun expression() = 1
abstract class C {
    abstract fun absent(): Boolean
    val member: Boolean
      get() { contract { returns(false) implies (this@C is C) }; return true }
    var plain: Int = 0
      set(value) { field = value }
    fun block() {}
    class Nested { fun f(cond: Boolean) { contract { returns() implies cond } } }
}
";
    let (mut fixture, file) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let contracts = vlie_hir_queries::file_contracts(fixture.db(), file);
    assert_eq!(contracts.len(), 4);
    assert!(matches!(
        &*contracts[0],
        [ContractEffect::ReturnsImplies {
            outcome: ContractReturn::True,
            ..
        }]
    ));
    assert!(matches!(
        &*contracts[1],
        [ContractEffect::ReturnsImplies {
            outcome: ContractReturn::False,
            ..
        }]
    ));
    assert!(contracts[2].is_empty());
    assert_eq!(
        &*contracts[3],
        &[ContractEffect::ReturnsImplies {
            outcome: ContractReturn::Normal,
            conclusion: ContractCond::BoolParam(ContractParam::Value(0)),
        }]
    );
}

#[test]
fn contract_queries_reject_unavailable_and_inapplicable_body_addresses() {
    use vlie_hir_queries::{FunctionLoc, InnerClass, InnerMember, InnerStep, ItemLoc};
    let source = "\
import kotlin.contracts.*
abstract class C {
    abstract fun abstractMember(): Boolean
    fun expression() = true
    val plain = true
    var prop: Int = 0
      set(value) { field = value }
    fun host() { class Local { fun f() {} } }
}
";
    let (mut fixture, file) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let vlie_item_tree::Item::Class(class) = &tree.items[0] else {
        panic!("class")
    };
    let class_loc = ItemLoc::top_level(0);
    let file_id = file.file_id(db);
    for (index, item) in class.members.iter().enumerate() {
        let index = index as u32;
        match item {
            vlie_item_tree::MemberItem::Method(f) if f.name.as_str() == "host" => {
                let root = FunctionLoc::of_member(db, file_id, class_loc.clone(), index);
                let inner = root.child(
                    db,
                    InnerStep {
                        class: InnerClass::Local(0),
                        member: InnerMember::Method(0),
                    },
                );
                assert!(function_contract(db, inner).is_empty());
            }
            vlie_item_tree::MemberItem::Method(_) => {
                assert!(
                    function_contract(
                        db,
                        FunctionLoc::of_member(db, file_id, class_loc.clone(), index)
                    )
                    .is_empty()
                );
            }
            vlie_item_tree::MemberItem::Property(_) => {
                assert!(
                    function_contract(
                        db,
                        FunctionLoc::accessor(db, file_id, class_loc.clone(), index, false)
                    )
                    .is_empty()
                );
                assert!(
                    function_contract(
                        db,
                        FunctionLoc::accessor(db, file_id, class_loc.clone(), index, true)
                    )
                    .is_empty()
                );
            }
            _ => {}
        }
    }
    assert!(
        function_contract(
            db,
            FunctionLoc::of_member(db, file_id, class_loc.clone(), u32::MAX)
        )
        .is_empty()
    );
    assert!(
        function_contract(
            db,
            FunctionLoc::accessor(db, file_id, class_loc.clone(), u32::MAX, false)
        )
        .is_empty()
    );
    assert!(
        function_contract(
            db,
            FunctionLoc::of_member(db, vlie_core::FileId::new(999), class_loc, 0)
        )
        .is_empty()
    );
}
