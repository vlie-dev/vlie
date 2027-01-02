// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_types::{ContractCond, ContractEffect, ContractParam, ContractReturn};
use vlie_hir_queries::{file_functions, function_contract};
use vlie_salsa::TestDb;

const HOST: &str = "fun host(cond: Boolean) { contract { returns() implies cond } }";

fn assert_contract(source: &str, allowed: bool) {
    let (mut fixture, file) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let host = file_functions(db, file)
        .into_iter()
        .find(|func| {
            func.function_item(db, tree)
                .is_some_and(|item| item.name.as_str() == "host")
        })
        .expect("host function");
    let effects = function_contract(db, host);
    let expected = if allowed {
        vec![ContractEffect::ReturnsImplies {
            outcome: ContractReturn::Normal,
            conclusion: ContractCond::BoolParam(ContractParam::Value(0)),
        }]
    } else {
        Vec::new()
    };
    assert_eq!(effects.as_ref(), expected.as_slice(), "{source}");
}

#[test]
fn item_tree_callable_applicability_contract_shadowing() {
    // All these declarations are parsed as real Kotlin headers. A contract
    // effect is extracted only if the leading call names kotlin.contracts.
    for (definition, shadows) in [
        ("fun contract(block: () -> Unit) {}", true),
        ("fun contract(block: () -> Unit, extra: Int = 0) {}", true),
        ("fun contract(vararg blocks: () -> Unit) {}", true),
        ("fun contract() {}", false),
        ("fun contract(a: () -> Unit, b: () -> Unit) {}", false),
        ("fun Foo.contract(block: () -> Unit) {}", false),
        ("val contract: (Unit) -> Unit = {}", true),
        ("val contract: String = \"\"", false),
        ("val contract: () -> Unit = {}", false),
        ("class contract(block: () -> Unit)", true),
        (
            "object contract { operator fun invoke(block: () -> Unit) {} }",
            true,
        ),
        ("interface contract", false),
        ("enum class contract { A }", false),
        ("annotation class contract", false),
        ("object contract", false),
        ("class contract()", false),
        ("typealias contract = Other", true),
    ] {
        assert_contract(
            &format!("import kotlin.contracts.*\n{definition}\n{HOST}"),
            !shadows,
        );
    }
    for (outer, shadows) in [
        (
            "class Outer { fun contract(block: () -> Unit) {}; class Nested { HOST } }",
            false,
        ),
        (
            "class Outer { fun contract(block: () -> Unit) {}; inner class Nested { HOST } }",
            true,
        ),
        (
            "object Outer { fun contract(block: () -> Unit) {}; class Nested { HOST } }",
            true,
        ),
        (
            "class Outer { val contract: (Unit) -> Unit = {}; HOST }",
            true,
        ),
        (
            "class Outer { val contract: (Unit) -> Unit = {}; class Nested { HOST } }",
            false,
        ),
        (
            "object Outer { val contract: (Unit) -> Unit = {}; class Nested { HOST } }",
            true,
        ),
        (
            "class Outer { class contract(block: () -> Unit); class Nested { HOST } }",
            true,
        ),
    ] {
        assert_contract(
            &format!("import kotlin.contracts.*\n{}", outer.replace("HOST", HOST)),
            !shadows,
        );
    }
    for import in ["import other.contract", "import other.foo as contract"] {
        assert_contract(
            &format!("{import}\nimport kotlin.contracts.*\n{HOST}"),
            false,
        );
    }
}

#[test]
fn companion_callable_type_and_member_shadow_star_import_only_when_applicable() {
    for (definition, shadows) in [
        (
            "class contract { companion object { operator fun invoke(block: () -> Unit) {} } }",
            true,
        ),
        (
            "class contract { companion object { fun invoke(block: () -> Unit) {} } }",
            false,
        ),
        (
            "class contract { companion object { operator fun invoke() {} } }",
            false,
        ),
        ("typealias contract = () -> Unit", false),
        ("typealias contract = Named", true),
    ] {
        assert_contract(
            &format!("import kotlin.contracts.*\n{definition}\n{HOST}"),
            !shadows,
        );
    }
    for (member, shadows) in [
        ("fun contract(block: () -> Unit) {}", true),
        ("val contract: (() -> Unit) -> Unit = {}", true),
        ("class contract(block: () -> Unit)", true),
        ("typealias contract = Named", true),
        ("fun contract() {}", false),
    ] {
        let source = format!(
            "import kotlin.contracts.*\nclass C {{ companion object {{ {member} }}; class Nested {{ {HOST} }} }}"
        );
        assert_contract(&source, !shadows);
    }
}

#[test]
fn package_contract_import_and_invalid_scope_paths_are_decided_from_header() {
    for (header, allowed) in [
        ("package kotlin.contracts", true),
        ("package kotlin.contracts.extra", false),
        ("import kotlin.contracts.contract", true),
        ("import kotlin.contracts.contract as renamed", false),
        ("import other.contracts.*", false),
        (
            "import kotlin.contracts.contract\nimport other.contract",
            true,
        ),
    ] {
        assert_contract(&format!("{header}\n{HOST}"), allowed);
    }

    use vlie_declaration_types::ItemLoc;
    use vlie_hir_queries::FunctionLoc;
    let (mut fixture, file) = TestDb::single_kotlin(
        "import kotlin.contracts.*\nclass C { fun contract(block: () -> Unit) {} }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let invalid = FunctionLoc::of_member(
        db,
        file.file_id(db),
        ItemLoc {
            top_level: 0,
            nesting: Box::new([u32::MAX]),
        },
        0,
    );
    assert!(function_contract(db, invalid).is_empty());
}
