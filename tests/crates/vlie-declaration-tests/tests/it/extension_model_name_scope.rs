// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_mocks::TestDb;

use vlie_declaration_index::ClassViewKey;
use vlie_extension_declarations::api_model::FileContext;

#[test]
fn default_package_class_exists_and_qualify_uses_preindexed_scope() {
    let mut db = TestDb::new();
    db.add_kotlin("annotation class DefaultPkgAnn");
    let (file, file_id) = db.add_kotlin(
        "import pkg.ImportedAnn as Aliased\n\
         annotation class LocalAnn\n\
         @DefaultPkgAnn @LocalAnn @Aliased class Sample",
    );
    db.seal_workspace();
    let tree = vlie_item_tree::queries::item_tree(db.db(), file);
    let key = ClassViewKey::of_file(db.db(), file_id);
    let ctx = FileContext::of_tree(db.db(), key, vlie_salsa::Language::Kotlin, tree);

    assert!(ctx.class_exists("", "DefaultPkgAnn"));
    assert!(!ctx.class_exists("", "MissingAnn"));
    assert_eq!(
        ctx.qualify(&["DefaultPkgAnn"]).as_deref(),
        Some("DefaultPkgAnn")
    );
    assert_eq!(ctx.qualify(&["LocalAnn"]).as_deref(), Some("LocalAnn"));
    assert_eq!(
        ctx.qualify(&["Aliased"]).as_deref(),
        Some("pkg.ImportedAnn")
    );
    assert_eq!(
        ctx.qualify(&["Aliased", "Nested"]).as_deref(),
        Some("pkg.ImportedAnn.Nested")
    );
}
