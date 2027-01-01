// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::TargetPlatform;

use vlie_ide_completion::completion::library_types::source_name;
use vlie_ide_symbol_queries::symbol::SymbolId;

/// A binary name reads as `classpath_types` spells the type, and the
/// Kotlin name of a mapped type leads to it.
#[test]
fn a_symbol_key_reads_as_the_source_name() {
    assert_eq!(source_name("java/util/Map$Entry"), "java.util.Map.Entry");
    assert_eq!(source_name("Plain"), "Plain");
    assert_eq!(
        vlie_declaration_types::jvm_mapped_name(
            "kotlin.collections.Map.Entry",
            TargetPlatform::Jvm
        ),
        "java.util.Map.Entry"
    );
    assert_eq!(
        SymbolId::library_type_key("java/util/Map@library"),
        Some("java/util/Map")
    );
    assert_eq!(SymbolId::library_type_key("java/util/Map#get():1@x"), None);
    assert_eq!(SymbolId::library_type_key("p/Mine"), None);
}
