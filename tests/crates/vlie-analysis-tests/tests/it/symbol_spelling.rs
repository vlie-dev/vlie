// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_symbols::spelling::aliased_uses;
use vlie_test_mocks::TestDb;

#[test]
fn aliased_uses_finds_short_string_template_reference() {
    let mut db = TestDb::new();
    db.add_kotlin("package lib\nval pad = \"x\"\n");
    let (file, _) =
        db.add_kotlin("package app\nimport lib.pad as fill\nfun use(): String = \"$fill\"\n");
    db.seal_workspace();
    let db_ref = db.db();
    let top =
        vlie_declaration_index::source_package_members(db_ref, file.file_id(db_ref), "lib", "pad");
    let first = top.first().expect("lib.pad");
    let decl = vlie_analysis_symbols::navigation::type_decl(
        db_ref,
        vlie_analysis_symbols::navigation::view_of(db_ref, file),
        first.facade,
    );
    let member = decl.member(db_ref, first.item_index).expect("pad member");
    let symbol = vlie_analysis_symbols::symbol::declared_symbol(
        db_ref,
        vlie_analysis_symbols::navigation::view_of(db_ref, file),
        &vlie_analysis_symbols::symbol::member_symbol(first.facade, &member),
    );
    let uses = aliased_uses(db_ref, file, &symbol);
    let text = file.content(db_ref);
    let texts: Vec<&str> = uses.iter().map(|r| &text[*r]).collect();
    assert_eq!(texts, ["fill"]);
}

#[test]
fn property_of_resolves_relocated_property_accessors_and_field() {
    use std::path::Path;
    use std::sync::Arc;
    use vlie_analysis_symbols::symbol::{class_stub, declared_symbol, property_of};
    use vlie_binary_declarations::KotlinMemberInfo;
    use vlie_declaration_index::{ClassViewKey, classpath_type_id};
    use vlie_hir_queries::{DefKind, MemberId};
    use vlie_salsa::{ClasspathInput, JarEntry};

    let jar_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures/relocated-annotations.jar");
    let mut fixture = TestDb::new();
    fixture.seal_workspace();
    let classpath =
        ClasspathInput::new(fixture.db(), Arc::from([JarEntry::new(jar_path, [0; 16])]));
    fixture.db_mut().set_classpath(classpath);
    let db = fixture.db();
    let tid = classpath_type_id(db, "shaded.ann", "AnnotatedHolder").expect("relocated class");
    let stub = class_stub(db, 0, &"shaded/ann/AnnotatedHolder.class".into()).expect("class stub");

    for part_name in ["getProp", "setProp", "prop"] {
        let (part_index, part) = stub
            .members
            .iter()
            .enumerate()
            .find(|(_, member)| {
                member.name == part_name
                    && matches!(
                        member.kotlin_info,
                        Some(KotlinMemberInfo::PropertyPart { .. })
                    )
            })
            .unwrap_or_else(|| panic!("expected PropertyPart {part_name}"));
        let owner = property_of(&stub, part)
            .unwrap_or_else(|| panic!("property_of must resolve relocated {part_name}"));
        assert_eq!(owner.name.as_str(), "prop");
        let part_id = MemberId::new(tid, u32::try_from(part_index).unwrap());
        let symbol = if part_name == "prop" {
            DefKind::Field(part_id)
        } else {
            DefKind::Function(part_id)
        };
        let DefKind::Property(property) = declared_symbol(db, ClassViewKey::POOL, &symbol) else {
            panic!("unique property declaration for {part_name}");
        };
        assert_eq!(property.owner, tid);
        let declaration = &stub.members[property.index as usize];
        assert!(matches!(
            declaration.kotlin_info,
            Some(KotlinMemberInfo::Property(_))
        ));
        assert!(std::ptr::eq(declaration, owner));
    }
}
