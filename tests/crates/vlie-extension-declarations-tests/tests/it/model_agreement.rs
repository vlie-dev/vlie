// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One declaration has one model, whether Vlie reads its source or the
//! class file javac or kotlinc made of it. The sources in
//! `fixtures/library-kinds` are both.

use vlie_declaration_index::{ClassViewKey, source_facade};
// It resolves the supertypes of a class, which a port asks for.
use vlie_declaration_resolution as _;
use vlie_extension_abi::{ClassDecl, Declaration, Modality};
use vlie_extension_declarations::{class_declaration, declared_member_declaration};
use vlie_salsa::{FileId, TestDb};

use crate::support::*;

const JAVA: &str = include_str!("../fixtures/library-kinds/Kinds.java");
const KOTLIN: &str = include_str!("../fixtures/library-kinds/Kinds.kt");
const TOPS: &str = include_str!("../fixtures/library-kinds/Tops.kt");

fn source(text: &str) -> (TestDb, FileId) {
    let mut db = TestDb::new();
    let (_, id) = if text == JAVA {
        db.add_java(text)
    } else {
        db.add_kotlin(text)
    };
    db.seal_workspace();
    (db, id)
}

fn library() -> TestDb {
    let mut db = TestDb::new();
    db.add_java("class Reader {}");
    set_classpath(&mut db, vec![library_kinds()]);
    db.seal_workspace();
    db
}

fn library_class(db: &TestDb, package: &str, path: &str) -> ClassDecl {
    class_declaration(db.db(), ClassViewKey::POOL, library_type(db, package, path))
        .unwrap_or_else(|| panic!("no {package}.{path}"))
}

/// `text` with each class by its simple name. A class file names it with its
/// package and the classes around it, and a source mostly by itself.
fn simple(text: &str) -> String {
    let mut out = String::new();
    let mut word = String::new();
    for c in text.chars().chain([' ']) {
        if c.is_alphanumeric() || c == '_' {
            word.push(c);
            continue;
        }
        let qualifies = c == '.' && !word.is_empty();
        if !qualifies {
            out.push_str(&word);
            out.push(c);
        }
        word.clear();
    }
    out.trim_end().to_owned()
}

/// The header of a class without the modifiers, each of which a class file
/// shows to the virtual machine in its own way, and without the arguments of
/// its annotations.
fn header(class: &ClassDecl) -> String {
    let class = ClassDecl {
        modifiers: Vec::new(),
        annotations: Vec::new(),
        ..class.clone()
    };
    simple(&head_text(&class))
}

/// The members of a class, each without its slot, its modifiers and its
/// annotations. A parameter of a Java class file has no name.
fn members(class: &ClassDecl) -> Vec<String> {
    let mut class = class.clone();
    let params = class
        .methods
        .iter_mut()
        .map(|method| &mut method.params)
        .chain(class.constructors.iter_mut().map(|c| &mut c.params));
    for params in params {
        for (at, param) in params.iter_mut().enumerate() {
            param.name = format!("p{at}").into();
            param.annotations.clear();
        }
    }
    for method in &mut class.methods {
        method.modifiers.clear();
        method.annotations.clear();
        // A source that leaves the type to inference says nothing of it.
        if method.returns.is_none() {
            method.returns = Some(ty("kotlin.Unit"));
        }
    }
    for field in &mut class.fields {
        field.modifiers.clear();
        field.annotations.clear();
        field.has_initializer = false;
    }
    for property in &mut class.properties {
        property.modifiers.clear();
        property.annotations.clear();
        property.has_initializer = false;
    }
    for constructor in &mut class.constructors {
        constructor.annotations.clear();
    }
    class_lines(&class)
        .iter()
        .skip(1)
        .map(|line| line.split_once(' ').map_or("", |(_, rest)| rest))
        .map(|line| simple(line).replace(": Unit!", ": Unit"))
        .collect()
}

const CLASSES: [(&str, &str, &[&str]); 2] = [
    (
        JAVA,
        "lib.java",
        &[
            "Kinds",
            "Kinds.Level",
            "Kinds.Point",
            "Kinds.Mark",
            "Kinds.Shape",
            "Kinds.Round",
            "Kinds.Inner",
            "Base",
        ],
    ),
    (
        KOTLIN,
        "lib.kotlin",
        &[
            "Mark",
            "Level",
            "Single",
            "Id",
            "Act",
            "Source",
            "Shape",
            "Shape.Round",
            "Rec",
            "Failure",
            "Host",
            "Host.Maker",
            "Host.Part",
        ],
    ),
];

#[test]
fn a_class_has_the_header_of_its_source_in_a_library() {
    let library = library();
    for (text, package, paths) in CLASSES {
        let (db, id) = source(text);
        for path in paths {
            assert_eq!(
                header(&library_class(&library, package, path)),
                header(&source_class(&db, id, package, path)),
                "{package}.{path}"
            );
        }
    }
}

/// A class file has more members than the source writes, such as accessors
/// and default constructors, and each one the source does write.
#[test]
fn every_member_of_a_source_is_in_its_library() {
    let library = library();
    for (text, package, paths) in CLASSES {
        let (db, id) = source(text);
        for path in paths {
            let compiled = members(&library_class(&library, package, path));
            for mut member in members(&source_class(&db, id, package, path)) {
                if package == "lib.java" {
                    // A class file of Java says nothing of null, and the
                    // language does of an enum's own methods.
                    member = member.replace('!', "");
                }
                // kotlinc makes the two methods of an enum static ones of Java.
                let enum_method = package == "lib.kotlin"
                    && (member.contains(" values()") || member.contains(" valueOf("));
                assert!(
                    enum_method || compiled.contains(&member),
                    "{package}.{path}: no `{member}` in {compiled:#?}"
                );
            }
        }
    }
}

/// The classes around a class, its package, and the member classes it lists
/// are the same, whatever their order.
#[test]
fn a_class_has_the_place_of_its_source_in_a_library() {
    let library = library();
    for (text, package, paths) in CLASSES {
        let (db, id) = source(text);
        for path in paths {
            let place = |class: ClassDecl| {
                let mut nested: Vec<_> = class
                    .nested
                    .iter()
                    .map(|nested| (nested.name.to_string(), nested.kind.as_str()))
                    .collect();
                nested.sort();
                (class.package, class.enclosing, nested)
            };
            assert_eq!(
                place(library_class(&library, package, path)),
                place(source_class(&db, id, package, path)),
                "{package}.{path}"
            );
        }
    }
}

/// A deprecated declaration is one in both, by its language's annotation.
#[test]
fn a_deprecated_declaration_is_deprecated_in_its_library() {
    fn deprecated(class: &ClassDecl) -> Vec<String> {
        let is = |annotations: &[vlie_extension_abi::AnnotationDecl]| {
            annotations.iter().any(|a| a.name == "Deprecated")
        };
        let mut found: Vec<String> = Vec::new();
        found.extend(is(&class.annotations).then(|| "class".into()));
        let fields = class.fields.iter().filter(|f| is(&f.annotations));
        found.extend(fields.map(|field| field.name.to_string()));
        let properties = class.properties.iter().filter(|p| is(&p.annotations));
        found.extend(properties.map(|property| property.name.to_string()));
        let methods = class.methods.iter().filter(|m| is(&m.annotations));
        // The getter of a deprecated property is marked in its place.
        let methods = methods.filter(|m| !m.name.starts_with("get"));
        found.extend(methods.map(|method| method.name.to_string()));
        found
    }
    let library = library();
    for (text, package, paths) in CLASSES {
        let (db, id) = source(text);
        for path in paths {
            assert_eq!(
                deprecated(&library_class(&library, package, path)),
                deprecated(&source_class(&db, id, package, path)),
                "{package}.{path}"
            );
        }
    }
}

/// A top-level declaration of the source is a member of its compiled facade.
#[test]
fn every_top_level_declaration_is_in_its_library() {
    let library = library();
    let facade = library_type(&library, "lib.kotlin", "TopsKt");
    let text = |declaration: Declaration| -> Option<String> {
        let text = match declaration {
            Declaration::Function(mut function) => {
                function.modifiers.clear();
                function.annotations.clear();
                function.returns.get_or_insert_with(|| ty("kotlin.Unit"));
                declaration_text(&Declaration::Function(function))
            }
            Declaration::Property(mut property) => {
                property.slot = 0;
                property.modifiers.clear();
                property.has_initializer = false;
                assert_eq!(property.modality, Modality::Final, "{}", property.name);
                declaration_text(&Declaration::Property(property))
            }
            _ => return None,
        };
        Some(simple(&text).replace(": Unit!", ": Unit"))
    };
    let compiled: Vec<_> = (0..)
        .map_while(|slot| {
            declared_member_declaration(library.db(), ClassViewKey::POOL, facade, slot)
        })
        .filter_map(text)
        .collect();
    let (db, id) = source(TOPS);
    let file = vlie_salsa::Db::lookup_file(db.db(), id).expect("the file");
    let facade = source_facade(db.db(), file).expect("its facade");
    let view = ClassViewKey::of_file(db.db(), id);
    let written: Vec<_> = (0..)
        .map_while(|slot| declared_member_declaration(db.db(), view, facade, slot))
        .filter_map(text)
        .collect();
    assert_eq!(written.len(), 3, "{written:?}");
    for declaration in written {
        assert!(
            compiled.contains(&declaration),
            "no `{declaration}` in {compiled:#?}"
        );
    }
}
