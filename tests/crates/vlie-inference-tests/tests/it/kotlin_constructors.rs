// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::{DefKind, Expr};
use vlie_salsa::TestDb;

/// A written name in a constructor's delegation expression or its lambda.
fn delegation_path<'db>(
    db: &'db dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
    name: &str,
) -> (
    vlie_hir_queries::FunctionLoc<'db>,
    vlie_hir_queries::ExprId<'db>,
) {
    let paths: Vec<_> = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .filter_map(|func| {
            let body = vlie_hir_queries::function_body(db, func);
            if body.body.constructor_delegations.is_empty() {
                return None;
            }
            body.body.exprs.iter().find_map(|(id, expr)| {
                matches!(expr, Expr::Path(path) if path.segments.len() == 1 && path.segments[0] == name)
                    .then_some((func, id))
            })
        })
        .collect();
    assert_eq!(paths.len(), 1, "one delegation path for `{name}`");
    paths[0]
}

#[test]
fn kotlin_inherited_uninitialized_member_does_not_shadow_an_available_value() {
    let (mut db, file) = TestDb::single_kotlin(
        "package p\nval x = 2\nopen class Base(v: Int) { val x = \"unavailable\" }\nclass Sub : Base(x)",
    );
    db.seal_workspace();
    let db = db.db();
    let (func, expr) = delegation_path(db, file, "x");
    let result = vlie_inference_bodies::inference(db, func);
    let Some(DefKind::Property(member)) = result.path_resolutions.get(expr).map(|id| id.kind)
    else {
        panic!("expected a property resolution");
    };
    assert_eq!(
        Some(member.owner),
        vlie_declaration_index::source_facade(db, file)
    );
    assert!(
        result
            .expr_types
            .get(expr)
            .unwrap()
            .is_bare(db, vlie_salsa::WellKnownType::KotlinInt)
    );
}

#[test]
fn kotlin_delegation_lambda_write_uses_the_available_setter() {
    let (mut db, file) = TestDb::single_kotlin(
        "package p\n@get:SinceKotlin(\"2.1\") var target = 0\nopen class Base(f: () -> Unit) { var target = \"unavailable\" }\nclass Sub : Base({ target = 1 })",
    );
    db.seal_workspace();
    let versions = vlie_core::TargetVersions {
        kotlin: vlie_core::KotlinVersion::V2_0,
        ..Default::default()
    };
    let versions = vlie_salsa::LanguageVersions::new(db.db(), Default::default(), versions);
    db.db_mut().set_language_versions(versions);
    let db = db.db();
    let (func, expr) = delegation_path(db, file, "target");
    let result = vlie_inference_bodies::inference(db, func);
    let Some(DefKind::Property(member)) = result.path_resolutions.get(expr).map(|id| id.kind)
    else {
        panic!("expected an available setter");
    };
    assert_eq!(
        Some(member.owner),
        vlie_declaration_index::source_facade(db, file)
    );
}

#[test]
fn kotlin_delegation_lambda_can_read_an_inherited_member_on_its_own_receiver() {
    let (mut db, file) = TestDb::single_kotlin(
        "package p\nopen class Base(f: Base.() -> Int) { val value = 1 }\nclass Sub : Base({ value })",
    );
    db.seal_workspace();
    let db = db.db();
    let (func, expr) = delegation_path(db, file, "value");
    let result = vlie_inference_bodies::inference(db, func);
    let Some(DefKind::Property(member)) = result.path_resolutions.get(expr).map(|id| id.kind)
    else {
        panic!("expected the receiver member");
    };
    assert_eq!(
        member
            .owner
            .fqn(db)
            .class_path
            .last()
            .map(|name| name.as_str()),
        Some("Base")
    );
}

#[test]
fn kotlin_implicit_it_read_records_selected_resolution_over_same_named_member() {
    let (mut db, file) = TestDb::single_kotlin(
        "open class Base(f: (Int) -> Int)\nclass A : Base({ it }) { val it = 1 }\nfun explicit(): Int { val it = 2; return it }",
    );
    db.seal_workspace();
    let db = db.db();
    let (func, expr) = delegation_path(db, file, "it");
    let result = vlie_inference_bodies::inference(db, func);
    assert!(result.reads_implicit_it(expr));
    assert!(result.path_resolutions.get(expr).is_none());

    let tree = vlie_item_tree::queries::item_tree(db, file);
    let explicit = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .find(|func| {
            func.function_item(db, tree)
                .is_some_and(|item| item.name.as_str() == "explicit")
        })
        .unwrap();
    let body = vlie_hir_queries::function_body(db, explicit);
    let result = vlie_inference_bodies::inference(db, explicit);
    let expr = body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| {
            matches!(expr, Expr::Path(path) if path.segments.len() == 1 && path.segments[0] == "it")
                .then_some(id)
        })
        .unwrap();
    assert!(!result.reads_implicit_it(expr));
    assert!(matches!(
        result.path_resolutions.get(expr).map(|id| id.kind),
        Some(DefKind::Local { .. })
    ));
}

#[test]
fn qualified_binary_classifiers_and_implicit_receivers() {
    use std::{path::Path, sync::Arc};
    use vlie_salsa::{ClasspathInput, JarEntry};

    let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() else {
        vlie_test_support::lacks("the Kotlin standard library jar", false);
        return;
    };
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let library = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures/qualified-factories.jar");
    let mut jars = vec![jdk.clone()];
    for path in [stdlib, library] {
        let hash = vlie_runtime::hash_file(&path).expect("fixture classpath jar");
        jars.push(JarEntry::new(path, *hash.as_bytes()));
    }
    let source = include_str!(
        "../../../vlie-binary-library-tests/tests/fixtures/qualified-factories/Client.kt"
    );
    let (mut test_db, file) = TestDb::single_kotlin(source);
    let classpath = ClasspathInput::new(test_db.db(), Arc::from(jars));
    test_db.db_mut().set_classpath(classpath);
    test_db.seal_workspace();
    let diagnostics = vlie_inference_bodies::type_diagnostics(test_db.db(), file);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn shaded_relocated_kotlin_class_resolves_without_ambiguity() {
    use std::{path::Path, sync::Arc};
    use vlie_salsa::{ClasspathInput, JarEntry};

    let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() else {
        vlie_test_support::lacks("the Kotlin standard library jar", false);
        return;
    };
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let library = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures/shaded-kotlin-parser.jar");
    let mut jars = vec![jdk.clone()];
    for path in [stdlib, library] {
        let hash = vlie_runtime::hash_file(&path).expect("fixture classpath jar");
        jars.push(JarEntry::new(path, *hash.as_bytes()));
    }
    let source = include_str!(
        "../../../vlie-binary-library-tests/tests/fixtures/shaded-kotlin-parser/Client.kt"
    );
    let (mut test_db, file) = TestDb::single_kotlin(source);
    let classpath = ClasspathInput::new(test_db.db(), Arc::from(jars));
    test_db.db_mut().set_classpath(classpath);
    test_db.seal_workspace();
    let diagnostics = vlie_inference_bodies::type_diagnostics(test_db.db(), file);
    assert!(
        diagnostics.is_empty(),
        "shaded Kotlin class must not report K06008 or mapping errors: {diagnostics:?}"
    );
}

#[test]
fn package_qualified_call_selects_binary_factory() {
    use std::sync::Arc;
    use vlie_binary_declarations::kotlin_model::KotlinClassifier;
    use vlie_salsa::{ClasspathInput, DeclOrigin, JarEntry};

    let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() else {
        vlie_test_support::lacks("the Kotlin standard library jar", false);
        return;
    };
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let hash = vlie_runtime::hash_file(&stdlib).expect("standard library jar");
    let jars = Arc::from([jdk.clone(), JarEntry::new(stdlib, *hash.as_bytes())]);
    let (mut test_db, file) = TestDb::single_kotlin("fun seeded() = kotlin.random.Random(42)");
    let classpath = ClasspathInput::new(test_db.db(), jars);
    test_db.db_mut().set_classpath(classpath);
    test_db.seal_workspace();
    let db = test_db.db();
    let func = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .next()
        .expect("seeded function");
    let result = vlie_inference_bodies::inference(db, func);
    let view = vlie_declaration_index::ClassViewKey::of_file(db, file.file_id(db));
    let selected = result.call_resolutions.iter().find_map(|(_, def)| {
        let DefKind::Function(member) = def.kind else {
            return None;
        };
        let declaration = vlie_declaration_index::type_decl_in(db, view, member.owner);
        let function = declaration.kotlin_member(member.index)?.function()?;
        let [parameter] = function.value_parameters.as_slice() else {
            return None;
        };
        (function.name == "Random")
            .then(|| (member.owner.origin(db), parameter.ty.classifier.clone()))
    });
    assert_eq!(
        selected,
        Some((
            DeclOrigin::Bytecode,
            KotlinClassifier::Class("kotlin.Int".into())
        )),
        "qualified call must select Random(Int); diagnostics: {:?}",
        result.diagnostics
    );
}

#[test]
fn kotlin_calls_record_only_the_selected_constructor() {
    let source = r#"
package p

class Box(val number: Int) {
    constructor(text: String) : this(0)
}

class Config(val count: Int = 0, val ready: Boolean)
fun Config(value: String) = value
class Task(vararg val names: String, val finish: () -> Unit)
class Variadic(vararg val values: Int)
class Choice(val value: Int = 0) {
    constructor(flag: Boolean = false) : this(0)
}
class Preferred(val value: Int) {
    constructor(value: Int, flag: Boolean = false) : this(value)
}

fun uses(xs: IntArray) {
    Box(1)
    Box("text")
    Box(false)
    Config(ready = true)
    Task("a", "b") {}
    Choice()
    Preferred(1)
    Variadic(1, 2)
    Variadic("wrong")
    Variadic(*xs)
    Box(*xs)
}
"#;
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let db = db.db();
    let func = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .find(|func| {
            func.function_item(db, vlie_item_tree::queries::item_tree(db, file))
                .is_some_and(|item| item.name.as_str() == "uses")
        })
        .expect("uses function");
    let body = vlie_hir_queries::function_body(db, func);
    let result = vlie_inference_bodies::inference(db, func);
    let mut calls: Vec<_> = body
        .body
        .exprs
        .iter()
        .filter(|(_, expr)| matches!(expr, Expr::Call { .. }))
        .filter_map(|(expr, _)| {
            Some((
                body.source_map
                    .expr_source(expr)?
                    .as_ref()?
                    .file_range(vlie_hir_queries::body_base_offset(db, func)),
                expr,
            ))
        })
        .collect();
    calls.sort_by_key(|(range, _)| range.start());
    let resolved: Vec<_> = calls
        .into_iter()
        .map(|(range, expr)| {
            result.constructor_resolution(expr).map(|resolved| {
                let DefKind::Constructor(member) = resolved.kind else {
                    panic!("expected constructor for {range:?}");
                };
                let decl = vlie_declaration_index::type_decl_in(
                    db,
                    vlie_declaration_index::ClassViewKey::POOL,
                    member.owner,
                );
                let found = decl
                    .member(db, member.index)
                    .expect("constructor declaration");
                let vlie_declaration_types::MemberDeclKind::Constructor { params, .. } = found.kind
                else {
                    panic!("expected constructor declaration for {range:?}");
                };
                params
                    .iter()
                    .map(|p| p.name.to_string())
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    assert_eq!(
        resolved,
        [
            Some(vec!["number".into()]),
            Some(vec!["text".into()]),
            None,
            Some(vec!["count".into(), "ready".into()]),
            Some(vec!["names".into(), "finish".into()]),
            None,
            Some(vec!["value".into()]),
            Some(vec!["values".into()]),
            None,
            Some(vec!["values".into()]),
            None,
        ]
    );
}

#[test]
fn kotlin_calls_record_class_file_constructors() {
    use std::{path::Path, sync::Arc};
    use vlie_salsa::{ClasspathInput, DeclOrigin, JarEntry};

    let (mut db, file) = TestDb::single_kotlin(
        "package p\nfun point() = com.example.DataPoint(y = 2.0, x = 1.0)\n\
         fun box() = com.example.Box(com.example.Dog(\"name\"))\n\
         fun badName() = com.example.DataPoint(left = 2.0, x = 1.0)\n\
         fun missingArgument() = com.example.Dog()\n\
         fun javaNamedArgument() = com.example.Dog(name = \"name\")",
    );
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-binary-library-tests/tests/fixtures");
    let jars = ["java-fixtures.jar", "kotlin-fixtures.jar"].map(|name| {
        let path = fixtures.join(name);
        let content = std::fs::read(&path).expect("fixture jar");
        let hash = vlie_core::ContentHash::of_bytes(&content);
        JarEntry::new(path, *hash.as_bytes())
    });
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let db = db.db();
    let mut selected = Vec::new();
    for func in vlie_hir_queries::file_functions(db, file) {
        let result = vlie_inference_bodies::inference(db, func);
        for (_, def) in result.constructor_resolutions() {
            let DefKind::Constructor(member) = def.kind else {
                panic!("expected class-file constructor");
            };
            assert_eq!(member.owner.origin(db), DeclOrigin::Bytecode);
            selected.push(
                member
                    .owner
                    .fqn(db)
                    .class_path
                    .last()
                    .expect("class name")
                    .to_string(),
            );
        }
    }
    selected.sort();
    assert_eq!(selected, ["Box", "DataPoint", "Dog"]);
}

#[test]
fn kotlin_implicit_constructions_name_the_class() {
    let source = "
class Bare
class BareBody { fun value() = 1 }
class BareGen<T>
class Holder { class Nested }
fun uses() {
    Bare()
    BareBody()
    BareGen<String>()
    Holder.Nested()
    Bare(1)
}";
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let db = db.db();
    let func = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .find(|func| {
            func.function_item(db, vlie_item_tree::queries::item_tree(db, file))
                .is_some_and(|item| item.name.as_str() == "uses")
        })
        .expect("uses function");
    let body = vlie_hir_queries::function_body(db, func);
    let result = vlie_inference_bodies::inference(db, func);
    let mut resolved = Vec::new();
    for (expr, data) in body.body.exprs.iter() {
        let Expr::Call {
            args, method_name, ..
        } = data
        else {
            continue;
        };
        let target = result.path_resolutions.get(expr);
        if args.is_empty() {
            let Some(DefKind::Type(owner)) = target.map(|def| def.kind) else {
                panic!("{method_name}() must name its class");
            };
            assert_eq!(owner.fqn(db).class_path.last(), Some(method_name));
            assert!(result.constructor_resolution(expr).is_none());
            resolved.push(method_name.as_str());
        } else {
            assert!(target.is_none(), "invalid default construction");
        }
    }
    resolved.sort_unstable();
    assert_eq!(resolved, ["Bare", "BareBody", "BareGen", "Nested"]);
}

#[test]
fn kotlin_calls_select_annotation_local_and_java_record_constructors() {
    let source = "
package p
annotation class Ann(val x: Int)
fun uses() {
    class Loc(val a: Int, val b: Int = 0)
    Ann(1)
    Loc(1)
    Loc(b = 2, a = 1)
    JRec(1)
    JRec(true)
}";
    let mut db = TestDb::new();
    let file = db.add_kotlin(source).0;
    db.add_java("package p; public record JRec(int value) { public JRec(boolean flag) { this(flag ? 1 : 0); } }");
    db.seal_workspace();
    let db = db.db();
    let func = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .find(|func| {
            func.function_item(db, vlie_item_tree::queries::item_tree(db, file))
                .is_some_and(|item| item.name.as_str() == "uses")
        })
        .expect("uses function");
    let body = vlie_hir_queries::function_body(db, func);
    let result = vlie_inference_bodies::inference(db, func);
    let mut selected = Vec::new();
    for (expr, data) in body.body.exprs.iter() {
        let Expr::Call { method_name, .. } = data else {
            continue;
        };
        let Some(DefKind::Constructor(member)) =
            result.constructor_resolution(expr).map(|d| d.kind)
        else {
            panic!("{method_name} must name its constructor");
        };
        assert_eq!(member.owner.fqn(db).class_path.last(), Some(method_name));
        if method_name == "Loc" {
            let local = vlie_hir_queries::local_class_item(db, member.owner).expect("local class");
            assert!(matches!(
                local.members[member.index as usize],
                vlie_item_tree::MemberItem::Constructor(_)
            ));
            selected.push("Loc".to_owned());
        } else {
            let decl = vlie_declaration_index::type_decl(db, member.owner);
            let found = decl
                .member(db, member.index)
                .expect("constructor declaration");
            let vlie_declaration_types::MemberDeclKind::Constructor { params, .. } = found.kind
            else {
                panic!("expected constructor declaration");
            };
            selected.push(format!("{method_name}:{}", params[0].name));
        }
    }
    selected.sort();
    assert_eq!(selected, ["Ann:x", "JRec:flag", "JRec:value", "Loc", "Loc"]);
}
