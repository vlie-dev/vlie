// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::panic::{AssertUnwindSafe, resume_unwind};
use std::sync::atomic::{AtomicBool, Ordering};

use vlie_salsa::TestDb;

use super::*;
use crate::api_model::api_type;

fn class<'a>(tree: &'a ItemTree, name: &str) -> &'a ClassItem {
    tree.items
        .iter()
        .find_map(|item| match item {
            Item::Class(c) if c.name.as_ref().is_some_and(|n| n.as_str() == name) => Some(c),
            _ => None,
        })
        .unwrap()
}

struct CancellingHost {
    info: [api::ExtensionInfo; 1],
    cancelled: AtomicBool,
}

impl api::ExtensionHost for CancellingHost {
    fn extensions(&self) -> &[api::ExtensionInfo] {
        &self.info
    }

    fn evaluate(
        &self,
        _id: &str,
        _class: &api::ClassDecl,
        _cancelled: &dyn Fn() -> bool,
    ) -> Result<api::PluginOutput, api::CallError> {
        if self.cancelled.swap(false, Ordering::Relaxed) {
            resume_unwind(Box::new(salsa::Cancelled::Local));
        }
        Ok(api::PluginOutput::default())
    }
}

/// The host's cancellation interrupts the query and is never recorded as
/// a plugin failure. Retrying evaluates the class again.
#[test]
fn host_cancellation_propagates_through_declarations() {
    let (mut db, file) = TestDb::single_java("@p.Gen class C {}");
    let host = Arc::new(CancellingHost {
        info: [api::ExtensionInfo {
            id: "cancel".into(),
            content_hash: [1; 32],
            referenced_names: vec!["p.Gen".into()],
            processor: None,
            annotations: vec!["p.Gen".into()],
            local_types: Vec::new(),
            helpers: Vec::new(),
            stripped_elements: Vec::new(),
            sneaky_throws_annotations: Vec::new(),
            config_files: Vec::new(),
            config_import: None,
        }],
        cancelled: AtomicBool::new(true),
    });
    db.db_mut()
        .set_extension_host(host, Default::default(), Default::default());
    let result = salsa::Cancelled::catch(AssertUnwindSafe(|| java_declarations(db.db(), file)));
    assert!(matches!(result, Err(salsa::Cancelled::Local)));
    let declarations = java_declarations(db.db(), file);
    assert!(declarations.failures().is_empty());
    assert!(Arc::ptr_eq(&declarations.tree, item_tree(db.db(), file)));
}

#[test]
fn kotlin_declaration_view_preserves_properties_and_object_kinds() {
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(
        "internal open class C {\n    lateinit var callback: suspend String.(Int) -> Unit\n    companion object {}\n    object Nested {}\n}\n",
    );
    let tree = item_tree(db.db(), file);
    let context = file_context(db.db(), file, tree);
    let view = class_decl(class(tree, "C"), "C", &[], &context);
    assert_eq!(view.access, api::Access::Internal);
    assert_eq!(view.modality, api::Modality::Open);
    let [property] = &view.properties[..] else {
        panic!("expected one property");
    };
    assert!(property.is_var);
    assert!(property.modifiers.iter().any(|m| m == "lateinit"));
    assert!(matches!(
        property.ty,
        Some(api::Type::Function {
            receiver: Some(_),
            suspend: true,
            ..
        })
    ));
    assert!(
        view.nested
            .iter()
            .any(|n| n.kind == api::ClassKind::CompanionObject)
    );
    assert!(view.nested.iter().any(|n| n.kind == api::ClassKind::Object));
}

#[test]
fn declaration_view_respects_implicit_modality() {
    let mut db = TestDb::new();
    let (java, _) = db.add_java(
        "sealed interface S permits C {} final class C implements S {} record R(int n) {} enum E { A } enum ES { A {} }",
    );
    let (kotlin, _) = db.add_kotlin(
        "sealed interface S {\n fun abstractMethod(): Int\n fun concreteMethod() = 1\n val abstractProperty: Int\n val concreteProperty: Int get() = 1\n}\nannotation class KAnnotation\n",
    );
    let tree = item_tree(db.db(), java);
    let context = file_context(db.db(), java, tree);
    assert_eq!(
        class_decl(class(tree, "S"), "S", &[], &context).modality,
        api::Modality::Sealed
    );
    assert_eq!(
        class_decl(class(tree, "R"), "R", &[], &context).modality,
        api::Modality::Final
    );
    assert_eq!(
        class_decl(class(tree, "E"), "E", &[], &context).modality,
        api::Modality::Final
    );
    assert_eq!(
        class_decl(class(tree, "ES"), "ES", &[], &context).modality,
        api::Modality::Sealed
    );
    let tree = item_tree(db.db(), kotlin);
    let context = file_context(db.db(), kotlin, tree);
    let view = class_decl(class(tree, "S"), "S", &[], &context);
    assert_eq!(view.modality, api::Modality::Sealed);
    assert_eq!(
        class_decl(class(tree, "KAnnotation"), "KAnnotation", &[], &context).modality,
        api::Modality::Final
    );
    assert_eq!(
        view.methods.iter().map(|m| m.modality).collect::<Vec<_>>(),
        [api::Modality::Abstract, api::Modality::Open]
    );
    assert!(view.methods[0].returns.is_some());
    assert_eq!(view.methods[1].returns, None);
    assert_eq!(
        view.properties
            .iter()
            .map(|p| p.modality)
            .collect::<Vec<_>>(),
        [api::Modality::Abstract, api::Modality::Open]
    );
}

#[test]
fn kotlin_declaration_view_preserves_source_kinds_and_modifiers() {
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(
        "value class V(val x: Int)\nfun interface F { fun f(): Int }\ndata class D(val x: Int) {\n inner class Inner\n typealias Alias = String\n inline fun String.extension() = length\n operator fun plus(other: D) = this\n infix fun combine(other: D) = this\n suspend fun run() {}\n companion object { const val N = 1 }\n}\nexpect class E\nactual class A\n",
    );
    let tree = item_tree(db.db(), file);
    let context = file_context(db.db(), file, tree);
    for (name, kind, modifier) in [
        ("V", api::ClassKind::ValueClass, "value"),
        ("F", api::ClassKind::FunInterface, "fun"),
        ("D", api::ClassKind::Class, "data"),
        ("E", api::ClassKind::Class, "expect"),
        ("A", api::ClassKind::Class, "actual"),
    ] {
        let view = class_decl(class(tree, name), name, &[], &context);
        assert_eq!(view.kind, kind);
        if modifier != "fun" {
            assert!(view.modifiers.iter().any(|m| m == modifier));
        }
    }
    let d = class(tree, "D");
    let view = class_decl(d, "D", &[], &context);
    assert!(
        view.nested
            .iter()
            .any(|n| n.kind == api::ClassKind::TypeAlias && n.name == "Alias")
    );
    for (name, modifier) in [
        ("extension", "inline"),
        ("plus", "operator"),
        ("combine", "infix"),
        ("run", "suspend"),
    ] {
        let method = view.methods.iter().find(|m| m.name == name).unwrap();
        assert!(method.modifiers.iter().any(|m| m == modifier));
        if name == "extension" {
            assert!(method.receiver.is_some());
            assert_eq!(method.returns, None);
        }
    }
    let nested = |kind, name: &str| {
        d.members
            .iter()
            .find_map(|member| match member {
                MemberItem::Nested(nested)
                    if nested.kind == kind
                        && nested.name.as_ref().map_or("Companion", Name::as_str) == name =>
                {
                    Some(nested)
                }
                _ => None,
            })
            .unwrap()
    };
    let inner = class_decl(nested(ClassKind::Class, "Inner"), "Inner", &[], &context);
    assert!(inner.modifiers.iter().any(|m| m == "inner"));
    let companion = class_decl(
        nested(ClassKind::CompanionObject, "Companion"),
        "Companion",
        &[],
        &context,
    );
    assert!(
        companion
            .properties
            .iter()
            .any(|p| p.modifiers.iter().any(|m| m == "const"))
    );
}

#[test]
fn context_function_type_is_not_reported_as_a_different_function_type() {
    let ty = TypeRef::Function {
        context: vec![TypeRef::Error].into_boxed_slice(),
        receiver: None,
        params: Box::default(),
        ret: Box::new(TypeRef::Error),
        suspend: false,
        nullable: Nullability::Unknown,
    };
    assert_eq!(api_type(&ty), api::Type::Other);
}
