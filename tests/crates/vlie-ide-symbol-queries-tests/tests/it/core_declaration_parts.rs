// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_mocks::TestDb;

use rowan::TextSize;
use vlie_ide_symbol_queries::declaration_parts::{PartKind, declaration_part, part_at};

fn at(text: &str, needle: &str) -> TextSize {
    TextSize::from(text.find(needle).unwrap() as u32)
}

#[test]
fn declaration_part_and_part_at_cover_java_headers_and_imports() {
    let text = "package p;\n\
                import module java.base;\n\
                import java.util.List;\n\
                @interface Ann {}\n\
                @Ann class Box<T> {\n\
                  void put(@Ann int count) {\n\
                    Runnable r = (int ignored) -> {};\n\
                  }\n\
                }\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_java(text);
    db.seal_workspace();
    let db = db.db();

    let box_sym = vlie_ide_symbol_queries::symbol_at(db, file, at(text, "Box")).unwrap();
    let tp = declaration_part(db, &box_sym, &[(PartKind::TypeParameter, 0)]).unwrap();
    assert_eq!(&text[tp.focus_range], "T");
    let ann = declaration_part(db, &box_sym, &[(PartKind::Annotation, 0)]).unwrap();
    assert_eq!(&text[ann.focus_range], "Ann");
    // Module import is excluded so index 0 is `import java.util.List;`.
    let imp = declaration_part(db, &box_sym, &[(PartKind::Import, 0)]).unwrap();
    assert_eq!(&text[imp.focus_range], "List");
    assert!(declaration_part(db, &box_sym, &[]).is_none());
    assert!(declaration_part(db, &box_sym, &[(PartKind::Parameter, 9)]).is_none());

    let put_sym = vlie_ide_symbol_queries::symbol_at(db, file, at(text, "put")).unwrap();
    let param = declaration_part(db, &put_sym, &[(PartKind::Parameter, 0)]).unwrap();
    assert_eq!(&text[param.focus_range], "count");
    let param_ann = declaration_part(
        db,
        &put_sym,
        &[(PartKind::Parameter, 0), (PartKind::Annotation, 0)],
    )
    .unwrap();
    assert_eq!(&text[param_ann.focus_range], "Ann");

    let (owner, part) = part_at(db, file, at(text, "count")).unwrap();
    assert!(owner == put_sym);
    assert_eq!(part, (PartKind::Parameter, 0));
    let (owner, part) = part_at(db, file, at(text, "T>")).unwrap();
    assert!(owner == box_sym);
    assert_eq!(part, (PartKind::TypeParameter, 0));
    assert!(part_at(db, file, at(text, "ignored")).is_none());
}

#[test]
fn java_declarator_and_record_component_parts_align_with_declaration_nodes() {
    let text = "@interface Ann {} class C { @Ann int first, second; }\n\
                enum E { @Ann ITEM }\n\
                record Pair(@Ann int left, int right) {}";
    let mut db = TestDb::new();
    let (file, _) = db.add_java(text);
    db.seal_workspace();
    let db = db.db();
    for name in ["first", "second", "ITEM"] {
        let symbol = vlie_ide_symbol_queries::symbol_at(db, file, at(text, name)).unwrap();
        let annotation = declaration_part(db, &symbol, &[(PartKind::Annotation, 0)]).unwrap();
        assert_eq!(&text[annotation.focus_range], "Ann", "{name}");
    }
    let pair = vlie_ide_symbol_queries::symbol_at(db, file, at(text, "Pair")).unwrap();
    for (index, name) in [(0, "left"), (1, "right")] {
        let component = declaration_part(db, &pair, &[(PartKind::Parameter, index)]).unwrap();
        assert_eq!(&text[component.focus_range], name);
        let (owner, part) = part_at(db, file, at(text, name)).unwrap();
        assert!(owner == pair);
        assert_eq!(part, (PartKind::Parameter, index));
    }
}

#[test]
fn declaration_part_splits_kotlin_class_parameter_annotation_roles() {
    let text = "package p\n\
                annotation class PropAnn\n\
                annotation class ParamAnn\n\
                class Box(@property:PropAnn @param:ParamAnn val size: Int)\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();
    let db = db.db();

    let prop = vlie_ide_symbol_queries::symbol_at(db, file, at(text, "size")).unwrap();
    let prop_ann = declaration_part(db, &prop, &[(PartKind::Annotation, 0)]).unwrap();
    assert_eq!(&text[prop_ann.focus_range], "PropAnn");
    assert!(declaration_part(db, &prop, &[(PartKind::Annotation, 1)]).is_none());
}
