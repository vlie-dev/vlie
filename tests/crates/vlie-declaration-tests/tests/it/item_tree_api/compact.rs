// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_item_tree::{Item, Modifiers};
use vlie_salsa::SourceFile;
use vlie_test_mocks::TestDb;

#[test]
fn empty_java_stem_defaults_to_main() {
    let mut db = TestDb::new();
    let (dot_java, _) = db.add_file_at(".java", "void main() {}", Language::Java);
    let (dir_dot_java, _) = db.add_file_at("/dir/.java", "void main() {}", Language::Java);
    let (normal, _) = db.add_file_at("/dir/App.java", "void main() {}", Language::Java);
    db.seal_workspace();

    let class_name = |sf: SourceFile| {
        let tree = vlie_item_tree::queries::item_tree(db.db(), sf);
        let Item::Class(class) = &tree.items[0] else {
            panic!("expected implicit class");
        };
        assert!(class.modifiers.contains(Modifiers::IMPLICIT));
        class.name.as_ref().map(|n| n.as_str().to_owned())
    };
    assert_eq!(class_name(dot_java).as_deref(), Some("Main"));
    assert_eq!(class_name(dir_dot_java).as_deref(), Some("Main"));
    assert_eq!(class_name(normal).as_deref(), Some("App"));
}
