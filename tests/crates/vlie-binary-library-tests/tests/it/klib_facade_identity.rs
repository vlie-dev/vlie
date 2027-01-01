// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_binary_archives::klib::*;

#[test]
fn facades_of_one_package_stay_apart_across_components() {
    assert_eq!(
        facade_name("fixture.lib", &["kmplib_commonMain"], "0_lib"),
        "fixture.lib.__kmplib_commonMain__0_lib"
    );
    assert_eq!(
        facade_name(
            "a",
            &["org.jetbrains.kotlinx:kotlinx-coroutines-core_nativeMain"],
            "0_a"
        ),
        "a.__org_jetbrains_kotlinx_kotlinx_coroutines_core_nativeMain__0_a"
    );
    assert_eq!(facade_name("", &[], "0_root"), "__0_root");
}

/// The source sets of one composite archive that share a module name,
/// as the standard library's do, keep apart facades.
#[test]
fn composite_components_with_one_module_name_stay_apart() {
    let contents = KlibContents {
        unique_name: Some("kotlin-stdlib-common".into()),
        classes: Vec::new(),
    };
    let facade = |prefix: &str| {
        facade_name("kotlin", &component_identity(prefix, &contents), "0_kotlin")
    };
    assert_eq!(
        facade("commonMain/default/"),
        "kotlin.__kotlin_stdlib_common__commonMain__0_kotlin"
    );
    assert_eq!(
        facade("webMain/default/"),
        "kotlin.__kotlin_stdlib_common__webMain__0_kotlin"
    );
    assert_eq!(
        facade("webMain/extra/"),
        "kotlin.__kotlin_stdlib_common__webMain__extra__0_kotlin"
    );
    assert_eq!(
        facade("default/"),
        "kotlin.__kotlin_stdlib_common__0_kotlin"
    );
}

#[test]
fn root_and_named_fragments_have_distinct_facades() {
    assert_eq!(
        fragment_path("linkdata/root_package/0_root.knm"),
        Some(("", "0_root"))
    );
    assert_eq!(
        fragment_path("linkdata/package_a.b/0_b.knm"),
        Some(("a.b", "0_b"))
    );
}

#[test]
fn metadata_fragments_require_direct_children() {
    for name in [
        "linkdata/root_package/sub/0_lib.knm",
        "linkdata/package_p/.knm",
        "linkdata/package_/0_lib.knm",
    ] {
        assert!(fragment_path(name).is_none(), "{name}");
    }
}
