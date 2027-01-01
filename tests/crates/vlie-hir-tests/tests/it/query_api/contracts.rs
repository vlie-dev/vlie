// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_types::{ContractCond, ContractEffect, ContractParam, ContractReturn};
    use vlie_binary_declarations::InvocationKind;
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
