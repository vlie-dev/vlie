// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for Kotlin-to-JVM declaration projection.

use vlie_salsa::{Db, TestDb, TypeId};

use vlie_item_tree::item_tree::{
    ClassItem, ClassKind, FieldItem, FunctionItem, Item, ItemTree, MemberItem, Modifiers, Name,
    Nullability, PrimitiveType, TypeRef, Visibility, WildcardBound,
};
use crate::override_visibility::VisibilityPair;
use vlie_declaration_types::ItemLoc;
use vlie_declaration_index::TypeScope;

use super::value_classes::ValueClasses;
use super::{JvmProjection, KotlinDecl, project};

/// Lightweight class resolver for `vlie-declarations-kotlin` unit tests where `vlie-name-resolution`
/// is not linked: walks `scope.enclosing` nested types, then the declaring
/// file's package in `workspace_type_index`.
fn test_class_named<'db>(
    db: &'db dyn Db,
    scope: TypeScope<'_, 'db>,
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    let TypeRef::Named {
        qualifier, name, ..
    } = ty.unannotated()
    else {
        return None;
    };
    if qualifier.is_empty() {
        for &enclosing in scope.enclosing {
            if let Some(nested) = vlie_declaration_index::declared_nested_type_id(db, enclosing, name.as_str()) {
                return Some(nested);
            }
        }
    }
    let file = db.lookup_file(scope.file)?;
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let pkg = tree
        .package
        .as_ref()
        .map(|p| {
            p.segments()
                .iter()
                .map(Name::as_str)
                .collect::<Vec<_>>()
                .join(".")
        })
        .unwrap_or_default();
    let index = vlie_declaration_index::workspace_type_index(db);
    if qualifier.is_empty() {
        return index.lookup(&pkg, name.as_str()).first().copied();
    }
    let first = qualifier[0].as_str();
    if let Some(&root) = index.lookup(&pkg, first).first() {
        let mut cur = root;
        for seg in qualifier[1..].iter().chain(std::iter::once(name)) {
            cur = vlie_declaration_index::declared_nested_type_id(db, cur, seg.as_str())?;
        }
        return Some(cur);
    }
    let target_pkg = qualifier
        .iter()
        .map(Name::as_str)
        .collect::<Vec<_>>()
        .join(".");
    index.lookup(&target_pkg, name.as_str()).first().copied()
}

fn projection(source: &str, facade: Option<&str>) -> JvmProjection {
    projection_with_module(source, facade, Some("main"))
}

fn projection_with_module(
    source: &str,
    facade: Option<&str>,
    module: Option<&str>,
) -> JvmProjection {
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(source);
    db.seal_workspace();
    let tree = vlie_item_tree::queries::item_tree(db.db(), file);
    project(
        tree,
        facade,
        &|_, _| VisibilityPair {
            member: Visibility::Public,
            setter: None,
        },
        &|_| None,
        module,
        ValueClasses::with_resolver(db.db(), file, tree, test_class_named),
    )
}

fn class<'a>(tree: &'a ItemTree, name: &str) -> &'a ClassItem {
    tree.items
        .iter()
        .find_map(|item| match item {
            Item::Class(c) if c.name.as_ref().is_some_and(|n| n.as_str() == name) => Some(c),
            _ => None,
        })
        .unwrap()
}

fn method<'a>(cls: &'a ClassItem, name: &str) -> &'a FunctionItem {
    cls.members
        .iter()
        .find_map(|m| match m {
            MemberItem::Method(f) if f.name.as_str() == name => Some(f),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing method {name}"))
}

fn field<'a>(cls: &'a ClassItem, name: &str) -> &'a FieldItem {
    cls.members
        .iter()
        .find_map(|m| match m {
            MemberItem::Field(f) if f.name.as_str() == name => Some(f),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing field {name}"))
}

fn member_names(class: &ClassItem) -> Vec<String> {
    class
        .members
        .iter()
        .filter_map(|m| match m {
            MemberItem::Method(f) => Some(format!("{}()", f.name)),
            MemberItem::Field(f) => Some(f.name.to_string()),
            MemberItem::Nested(c) => c.name.as_ref().map(|n| format!("class {n}")),
            _ => None,
        })
        .collect()
}

#[test]
fn wildcard_annotations_follow_the_type_argument() {
    let view = projection(
        "class Sample { fun words(x: List<@JvmWildcard String>): \
         List<@JvmSuppressWildcards String> = x }",
        None,
    );
    let sample = class(&view.tree, "Sample");
    let MemberItem::Method(f) = &sample.members[0] else {
        panic!("words")
    };
    let TypeRef::Named { type_args, .. } = &f.params[0].type_ref else {
        panic!("list")
    };
    assert!(matches!(
        type_args[0],
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, _))
        }
    ));
    let Some(TypeRef::Named { type_args, .. }) = &f.return_type else {
        panic!("list")
    };
    assert!(matches!(type_args[0], TypeRef::Named { .. }));
}

#[test]
fn declaration_site_variance_wildcards_follow_kotlinc_rules() {
    let view = projection(
        "class Sample {\n\
             fun params(\n\
                 a: Set<Annotation>,\n\
                 b: Set<String>,\n\
                 c: List<Number>,\n\
                 d: List<Any>,\n\
                 e: Comparable<String>,\n\
                 f: MutableList<List<Number>>,\n\
                 g: Map<Number, Number>,\n\
                 h: Map.Entry<Number, Number>,\n\
             ): Set<Annotation> = a\n\
             var prop: List<Number> = emptyList()\n\
             @JvmSuppressWildcards\n\
             fun suppressed(a: Set<Annotation>, @JvmSuppressWildcards(false) b: Set<Annotation>): \
                 Set<Annotation> = a\n\
         }\n\
         @JvmSuppressWildcards(false)\n\
         class UnsuppressedReturns {\n\
             fun retList(): List<Number> = emptyList()\n\
             fun retNested(): List<List<Number>> = emptyList()\n\
             val propVal: List<Number> = emptyList()\n\
             @JvmField val fieldVal: List<Number> = emptyList()\n\
             @JvmSuppressWildcards(true)\n\
             fun overrideTrue(x: List<Number>): List<Number> = x\n\
         }\n",
        None,
    );
    let sample = class(&view.tree, "Sample");
    fn arg(ty: &TypeRef, index: usize) -> &TypeRef {
        match ty {
            TypeRef::Named { type_args, .. } => &type_args[index],
            other => panic!("expected named type, got {other:?}"),
        }
    }

    let params = method(sample, "params");
    assert!(matches!(
        arg(&params.params[0].type_ref, 0),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, _))
        }
    ));
    assert!(matches!(
        arg(&params.params[1].type_ref, 0),
        TypeRef::Named { .. }
    ));
    assert!(matches!(
        arg(&params.params[2].type_ref, 0),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, _))
        }
    ));
    assert!(matches!(
        arg(&params.params[3].type_ref, 0),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, _))
        }
    ));
    assert!(matches!(
        arg(&params.params[4].type_ref, 0),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Super, _))
        }
    ));
    assert!(matches!(
        arg(arg(&params.params[5].type_ref, 0), 0),
        TypeRef::Named { .. }
    ));
    // Map<Number, Number> -> Map<Number, ? extends Number>
    assert!(matches!(
        arg(&params.params[6].type_ref, 0),
        TypeRef::Named { .. }
    ));
    assert!(matches!(
        arg(&params.params[6].type_ref, 1),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, _))
        }
    ));
    // Map.Entry<Number, Number> -> Map.Entry<? extends Number, ? extends Number>
    assert!(matches!(
        arg(&params.params[7].type_ref, 0),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, _))
        }
    ));
    assert!(matches!(
        arg(&params.params[7].type_ref, 1),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, _))
        }
    ));
    assert!(matches!(
        arg(params.return_type.as_ref().unwrap(), 0),
        TypeRef::Named { .. }
    ));

    assert!(matches!(
        arg(method(sample, "getProp").return_type.as_ref().unwrap(), 0),
        TypeRef::Named { .. }
    ));
    assert!(matches!(
        arg(&method(sample, "setProp").params[0].type_ref, 0),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, _))
        }
    ));

    let suppressed = method(sample, "suppressed");
    assert!(matches!(
        arg(&suppressed.params[0].type_ref, 0),
        TypeRef::Named { .. }
    ));
    assert!(matches!(
        arg(&suppressed.params[1].type_ref, 0),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, _))
        }
    ));

    // Class-level @JvmSuppressWildcards(false) inherits into return, nested
    // return, getter, and field.
    let unsuppressed = class(&view.tree, "UnsuppressedReturns");
    assert!(matches!(
        arg(
            method(unsuppressed, "retList")
                .return_type
                .as_ref()
                .unwrap(),
            0
        ),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, _))
        }
    ));
    let TypeRef::Wildcard {
        bound: Some((WildcardBound::Extends, inner_list)),
    } = arg(
        method(unsuppressed, "retNested")
            .return_type
            .as_ref()
            .unwrap(),
        0,
    )
    else {
        panic!("expected outer return wildcard");
    };
    assert!(matches!(
        arg(inner_list, 0),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, _))
        }
    ));
    assert!(matches!(
        arg(
            method(unsuppressed, "getPropVal")
                .return_type
                .as_ref()
                .unwrap(),
            0
        ),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, _))
        }
    ));
    assert!(matches!(
        arg(&field(unsuppressed, "fieldVal").type_ref, 0),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, _))
        }
    ));
    let override_true = method(unsuppressed, "overrideTrue");
    assert!(matches!(
        arg(&override_true.params[0].type_ref, 0),
        TypeRef::Named { .. }
    ));
    assert!(matches!(
        arg(override_true.return_type.as_ref().unwrap(), 0),
        TypeRef::Named { .. }
    ));
}

#[test]
fn record_components_have_java_accessors_wildcards_and_member_names() {
    let view = projection(
        "@JvmRecord data class Point(val x: Int, val items: List<Number>) {\n\
             constructor(x: Int) : this(x, emptyList())\n\
         }\n\
         @JvmRecord class SecondaryOnly {\n\
             constructor(x: Int)\n\
         }\n",
        None,
    );
    let point = class(&view.tree, "Point");
    assert_eq!(point.kind, ClassKind::Record);
    assert!(point.modifiers.contains(Modifiers::FINAL));
    assert_eq!(point.record_components.len(), 2);
    // Component type uses return/field wildcard policy (no `? extends Number`).
    let TypeRef::Named { type_args, .. } = &point.record_components[1].type_ref else {
        panic!("expected List");
    };
    assert!(matches!(type_args[0], TypeRef::Named { .. }));
    for component in &point.record_components {
        let accessor = method(point, component.name.as_str());
        assert_eq!(accessor.return_type.as_ref(), Some(&component.type_ref));
        let recorded = view.member_names(accessor.ast_id).unwrap();
        assert!(
            recorded.iter().any(|n| n.name == component.name.as_str()),
            "expected record accessor name {} in {recorded:?}",
            component.name
        );
    }
    let secondary_only = class(&view.tree, "SecondaryOnly");
    assert!(secondary_only.record_components.is_empty());
}

#[test]
fn a_companion_puts_its_statics_on_the_outer_class() {
    let p = projection(
        "class Outer { companion object { @JvmField val NAME = \"n\"; const val LIMIT = 2; \
         @JvmStatic fun make(): Outer = Outer(); fun plain(): Int = 1 } }\n",
        None,
    );
    let outer = class(&p.tree, "Outer");
    assert_eq!(
        member_names(outer),
        ["class Companion", "Companion", "NAME", "LIMIT", "make()"]
    );
    let companion_field = field(outer, "Companion");
    assert!(matches!(
        &companion_field.type_ref,
        TypeRef::Named { qualifier, name, .. }
            if name.as_str() == "Companion"
                && qualifier.iter().map(Name::as_str).eq(["Outer"])
    ));
    let MemberItem::Nested(companion) = &outer.members[0] else {
        panic!("expected the companion");
    };
    assert_eq!(member_names(companion), ["make()", "plain()"]);
    // The outer class's `NAME` comes from the companion's first member.
    assert_eq!(
        p.kotlin_decl(&ItemLoc::top_level(0), 2),
        KotlinDecl {
            loc: ItemLoc::top_level(0).nested(0),
            member_index: Some(0),
        }
    );
}

#[test]
fn a_property_is_its_accessors_and_a_private_field() {
    let p = projection(
        "class Box(var name: String) { val isOpen: Boolean = true }\n",
        None,
    );
    let names = member_names(class(&p.tree, "Box"));
    assert!(names.contains(&"isOpen()".to_owned()), "{names:?}");
    assert!(names.contains(&"isOpen".to_owned()), "{names:?}");
}

#[test]
fn an_object_has_its_instance() {
    let p = projection("object Registry { @JvmStatic fun make() = 1 }\n", None);
    let registry = class(&p.tree, "Registry");
    assert_eq!(member_names(registry), ["make()", "INSTANCE"]);
    let MemberItem::Method(make) = &registry.members[0] else {
        panic!("expected a method");
    };
    assert!(make.modifiers.contains(Modifiers::STATIC));
}

#[test]
fn the_facade_holds_the_top_level_members_with_jvm_types() {
    let p = projection(
        "@JvmOverloads fun pad(s: String, w: Int = 1): String = s\nval limit: Int = 3\n",
        Some("UtilKt"),
    );
    let facade = class(&p.tree, "UtilKt");
    assert_eq!(
        member_names(facade),
        ["pad()", "pad()", "getLimit()", "limit"]
    );
    let MemberItem::Method(get_limit) = &facade.members[2] else {
        panic!("expected the getter");
    };
    assert_eq!(
        get_limit.return_type,
        Some(TypeRef::Primitive(PrimitiveType::Int))
    );
    assert!(get_limit.modifiers.contains(Modifiers::STATIC));
}

#[test]
fn default_final_modifiers_and_final_override_property() {
    let p = projection(
        "class Closed {\n\
             fun closedMethod() {}\n\
         }\n\
         open class Base {\n\
             open fun openMethod() {}\n\
             open val openProp: Int = 1\n\
         }\n\
         abstract class Abs {\n\
             abstract fun absMethod()\n\
         }\n\
         sealed class Sealed\n\
         open class Sub : Base() {\n\
             override fun openMethod() {}\n\
             final override val openProp: Int = 2\n\
         }\n\
         open class FinalMethodSub : Base() {\n\
             final override fun openMethod() {}\n\
         }\n",
        None,
    );
    let closed = class(&p.tree, "Closed");
    assert!(closed.modifiers.contains(Modifiers::FINAL));
    assert!(
        method(closed, "closedMethod")
            .modifiers
            .contains(Modifiers::FINAL)
    );

    let base = class(&p.tree, "Base");
    assert!(!base.modifiers.contains(Modifiers::FINAL));
    assert!(
        !method(base, "openMethod")
            .modifiers
            .contains(Modifiers::FINAL)
    );
    assert!(
        !method(base, "getOpenProp")
            .modifiers
            .contains(Modifiers::FINAL)
    );

    let abs = class(&p.tree, "Abs");
    assert!(!abs.modifiers.contains(Modifiers::FINAL));
    assert!(
        !method(abs, "absMethod")
            .modifiers
            .contains(Modifiers::FINAL)
    );

    let sealed = class(&p.tree, "Sealed");
    assert!(!sealed.modifiers.contains(Modifiers::FINAL));
    assert!(sealed.modifiers.contains(Modifiers::ABSTRACT));

    let sub = class(&p.tree, "Sub");
    assert!(
        !method(sub, "openMethod")
            .modifiers
            .contains(Modifiers::FINAL)
    );
    assert!(
        method(sub, "getOpenProp")
            .modifiers
            .contains(Modifiers::FINAL)
    );

    let final_sub = class(&p.tree, "FinalMethodSub");
    assert!(
        method(final_sub, "openMethod")
            .modifiers
            .contains(Modifiers::FINAL)
    );
}

#[test]
fn suspend_function_type_and_high_arity_function_n() {
    let params_23 = (0..23).map(|_| "Int").collect::<Vec<_>>().join(", ");
    let source = format!(
        "class Sample {{\n\
             fun run(f: suspend (String) -> Int) {{}}\n\
             fun never(f: suspend () -> Nothing) {{}}\n\
             fun nullableNever(f: suspend () -> Nothing?) {{}}\n\
             fun many(f: ({params_23}) -> String) {{}}\n\
         }}\n"
    );
    let p = projection(&source, None);
    let sample = class(&p.tree, "Sample");

    let run = method(sample, "run");
    let TypeRef::Named {
        name, type_args, ..
    } = &run.params[0].type_ref
    else {
        panic!("expected Function2");
    };
    assert_eq!(name.as_str(), "Function2");
    assert_eq!(type_args.len(), 3);
    assert!(matches!(
        &type_args[1],
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Super, inner))
        } if matches!(
            inner.as_ref(),
            TypeRef::Named { name, type_args, .. }
                if name.as_str() == "Continuation" && type_args.len() == 1
        )
    ));
    assert!(matches!(
        &type_args[2],
        TypeRef::Named { name, .. } if name.as_str() == "Object"
    ));

    let never = method(sample, "never");
    let TypeRef::Named {
        name, type_args, ..
    } = &never.params[0].type_ref
    else {
        panic!("expected Function1");
    };
    assert_eq!(name.as_str(), "Function1");
    assert!(matches!(
        &type_args[0],
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Super, inner))
        } if matches!(
            inner.as_ref(),
            TypeRef::Named { name, type_args, .. }
                if name.as_str() == "Continuation"
                    && matches!(type_args.as_ref(), [TypeRef::Wildcard { bound: None }])
        )
    ));

    let nullable_never = method(sample, "nullableNever");
    let TypeRef::Named { type_args, .. } = &nullable_never.params[0].type_ref else {
        panic!("expected Function1");
    };
    assert!(matches!(
        &type_args[0],
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Super, inner))
        } if matches!(
            inner.as_ref(),
            TypeRef::Named { name, type_args, .. }
                if name.as_str() == "Continuation" && type_args.is_empty()
        )
    ));

    let many = method(sample, "many");
    assert!(matches!(
        &many.params[0].type_ref,
        TypeRef::Named { name, type_args, .. }
            if name.as_str() == "FunctionN" && type_args.len() == 1
    ));
}

#[test]
fn nullable_unit_return_is_not_void() {
    let p = projection(
        "class Sample {\n\
             fun returnsVoid(): Unit {}\n\
             fun returnsNullableUnit(): Unit? = null\n\
         }\n",
        None,
    );
    let sample = class(&p.tree, "Sample");
    assert_eq!(
        method(sample, "returnsVoid").return_type,
        Some(TypeRef::Primitive(PrimitiveType::Void))
    );
    assert!(matches!(
        method(sample, "returnsNullableUnit").return_type,
        Some(TypeRef::Named {
            ref qualifier,
            ref name,
            nullable: Nullability::Nullable,
            ..
        }) if name.as_str() == "Unit"
            && qualifier.iter().map(Name::as_str).eq(["kotlin"])
    ));
}

#[test]
fn array_star_in_and_out_projections() {
    let p = projection(
        "class Sample {\n\
             fun star(a: Array<*>) {}\n\
             fun contra(a: Array<in String>) {}\n\
             fun cov(a: Array<out String>) {}\n\
             fun unsuppressed(a: Array<@JvmSuppressWildcards(false) List<Number>>) {}\n\
         }\n",
        None,
    );
    let sample = class(&p.tree, "Sample");
    for fn_name in ["star", "contra"] {
        assert!(matches!(
            &method(sample, fn_name).params[0].type_ref,
            TypeRef::Array { element, .. }
                if matches!(
                    element.as_ref(),
                    TypeRef::Named { qualifier, name, .. }
                        if name.as_str() == "Object"
                            && qualifier.iter().map(Name::as_str).eq(["java", "lang"])
                )
        ));
    }
    assert!(matches!(
        &method(sample, "cov").params[0].type_ref,
        TypeRef::Array { element, .. }
            if matches!(
                element.as_ref(),
                TypeRef::Named { qualifier, name, .. }
                    if name.as_str() == "String"
                        && qualifier.iter().map(Name::as_str).eq(["java", "lang"])
            )
    ));
    assert!(matches!(
        &method(sample, "unsuppressed").params[0].type_ref,
        TypeRef::Array { element, .. }
            if matches!(
                element.as_ref(),
                TypeRef::Named { type_args, .. }
                    if matches!(
                        type_args.first(),
                        Some(TypeRef::Wildcard {
                            bound: Some((WildcardBound::Extends, _))
                        })
                    )
            )
    ));
}

#[test]
fn unqualified_nested_value_class_and_type_param_shadowing() {
    let p = projection(
        "package p\n\
         @JvmInline value class TopId(val raw: Int)\n\
         class Outer {\n\
             @JvmInline value class LocalId(val raw: Int)\n\
             fun takeLocal(id: LocalId): LocalId = id\n\
             fun <TopId> shadowed(x: TopId): TopId = x\n\
         }\n",
        None,
    );
    let outer = class(&p.tree, "Outer");
    let take_local = outer
        .members
        .iter()
        .find_map(|m| match m {
            MemberItem::Method(f) if f.name.as_str().starts_with("takeLocal-") => Some(f),
            _ => None,
        })
        .expect("nested value class must unbox and mangle");
    assert_eq!(
        take_local.params[0].type_ref,
        TypeRef::Primitive(PrimitiveType::Int)
    );
    assert_eq!(
        take_local.return_type,
        Some(TypeRef::Primitive(PrimitiveType::Int))
    );

    let shadowed = method(outer, "shadowed");
    assert_eq!(shadowed.name.as_str(), "shadowed");
    assert!(matches!(
        &shadowed.params[0].type_ref,
        TypeRef::Named { qualifier, name, .. }
            if qualifier.is_empty() && name.as_str() == "TopId"
    ));
}

#[test]
fn jvm_overloads_recomputes_value_class_hash_per_overload() {
    let p = projection(
        "package p\n\
         @JvmInline value class Count(val raw: Int)\n\
         class Sample {\n\
             @JvmOverloads fun f(a: Int, b: Count = Count(1)): Int = a\n\
         }\n",
        None,
    );
    let sample = class(&p.tree, "Sample");
    let methods: Vec<&FunctionItem> = sample
        .members
        .iter()
        .filter_map(|m| match m {
            MemberItem::Method(f) => Some(f),
            _ => None,
        })
        .collect();
    assert_eq!(methods.len(), 2);
    assert!(methods[0].name.as_str().starts_with("f-"));
    assert_eq!(methods[0].params.len(), 2);
    assert_eq!(methods[1].name.as_str(), "f");
    assert_eq!(methods[1].params.len(), 1);
}

#[test]
fn companion_lateinit_and_jvm_static_jvm_overloads() {
    let p = projection(
        "class Outer {\n\
             companion object {\n\
                 lateinit var late: String\n\
                 @JvmStatic @JvmOverloads fun build(a: Int, b: Int = 1): Int = a + b\n\
             }\n\
         }\n",
        None,
    );
    let outer = class(&p.tree, "Outer");
    let late = field(outer, "late");
    assert!(late.modifiers.contains(Modifiers::STATIC));

    let builds: Vec<&FunctionItem> = outer
        .members
        .iter()
        .filter_map(|m| match m {
            MemberItem::Method(f) if f.name.as_str() == "build" => Some(f),
            _ => None,
        })
        .collect();
    assert_eq!(builds.len(), 2);
    assert!(
        builds
            .iter()
            .all(|f| f.modifiers.contains(Modifiers::STATIC))
    );
    assert_eq!(builds[0].params.len(), 2);
    assert_eq!(builds[1].params.len(), 1);
}

#[test]
fn throws_and_jvm_synthetic_on_constructors_and_accessors() {
    let p = projection(
        "class Sample {\n\
             @Throws(java.io.IOException::class) constructor(a: Int)\n\
             @JvmSynthetic constructor(a: String)\n\
             @get:Throws(java.io.IOException::class)\n\
             @set:Throws(java.lang.IllegalStateException::class)\n\
             var checked: Int = 1\n\
             val explicitThrows: Int\n\
                 @Throws(java.io.IOException::class) get() = 1\n\
             @get:JvmSynthetic var hiddenGet: Int = 1\n\
             @set:JvmSynthetic var hiddenSet: Int = 1\n\
             @JvmSynthetic val hiddenAll: Int = 1\n\
         }\n",
        None,
    );
    let sample = class(&p.tree, "Sample");
    let ctors: Vec<_> = sample
        .members
        .iter()
        .filter_map(|m| match m {
            MemberItem::Constructor(c) => Some(c),
            _ => None,
        })
        .collect();
    assert_eq!(ctors.len(), 1);
    assert!(matches!(
        ctors[0].throws.as_ref(),
        [TypeRef::Named { name, .. }] if name.as_str() == "IOException"
    ));

    assert!(matches!(
        method(sample, "getChecked").throws.as_ref(),
        [TypeRef::Named { name, .. }] if name.as_str() == "IOException"
    ));
    assert!(matches!(
        method(sample, "setChecked").throws.as_ref(),
        [TypeRef::Named { name, .. }] if name.as_str() == "IllegalStateException"
    ));
    assert!(matches!(
        method(sample, "getExplicitThrows").throws.as_ref(),
        [TypeRef::Named { name, .. }] if name.as_str() == "IOException"
    ));

    let names = member_names(sample);
    assert!(!names.contains(&"getHiddenGet()".to_owned()));
    assert!(names.contains(&"setHiddenGet()".to_owned()));
    assert!(names.contains(&"getHiddenSet()".to_owned()));
    assert!(!names.contains(&"setHiddenSet()".to_owned()));
    assert!(!names.contains(&"getHiddenAll()".to_owned()));
    assert!(!names.contains(&"hiddenAll".to_owned()));
}

#[test]
fn qualifier_args_are_projected() {
    let p = projection(
        "class Outer<T> { inner class Inner<U> }\n\
         class Use { fun take(x: Outer<Int>.Inner<String>) {} }\n",
        None,
    );
    let use_cls = class(&p.tree, "Use");
    let TypeRef::Named {
        qualifier_args,
        type_args,
        ..
    } = &method(use_cls, "take").params[0].type_ref
    else {
        panic!("expected Outer<Int>.Inner<String>");
    };
    assert!(matches!(
        qualifier_args.first().and_then(|a| a.first()),
        Some(TypeRef::Named { qualifier, name, .. })
            if name.as_str() == "Integer"
                && qualifier.iter().map(Name::as_str).eq(["java", "lang"])
    ));
    assert!(matches!(
        type_args.first(),
        Some(TypeRef::Named { qualifier, name, .. })
            if name.as_str() == "String"
                && qualifier.iter().map(Name::as_str).eq(["java", "lang"])
    ));
}

#[test]
fn empty_module_name_yields_none_and_no_bare_dollar() {
    let p = projection_with_module("class S { internal fun f() {} }\n", None, Some(""));
    assert_eq!(p.module_name, None);
    let s = class(&p.tree, "S");
    assert_eq!(method(s, "f").name.as_str(), "f");
}

#[test]
fn type_parameters_shadow_kotlin_builtins_in_projection() {
    let p = projection(
        "class C<Int, Unit, String, Nothing> {\n\
             fun all(i: Int, u: Unit, s: String, n: Nothing): Unit = u\n\
             fun nullable(i: Int?): Nothing? = null\n\
         }\n\
         class Methods {\n\
             suspend fun <Nothing> f(): Nothing = TODO()\n\
             fun <Unit> g(): Unit = TODO()\n\
             fun <Int> h(x: Int): Int = x\n\
             fun <Map> mapEntry(e: Map.Entry): Map = TODO()\n\
         }\n",
        None,
    );

    let is_unqualified = |ty: &TypeRef, expected: &str, expected_nullability: Nullability| {
        matches!(
            ty,
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                nullable,
                ..
            } if qualifier.is_empty()
                && name.as_str() == expected
                && type_args.is_empty()
                && *nullable == expected_nullability
        )
    };

    let c = class(&p.tree, "C");
    let all = method(c, "all");
    assert!(is_unqualified(
        &all.params[0].type_ref,
        "Int",
        Nullability::NotNull
    ));
    assert!(is_unqualified(
        &all.params[1].type_ref,
        "Unit",
        Nullability::NotNull
    ));
    assert!(is_unqualified(
        &all.params[2].type_ref,
        "String",
        Nullability::NotNull
    ));
    assert!(is_unqualified(
        &all.params[3].type_ref,
        "Nothing",
        Nullability::NotNull
    ));
    assert!(is_unqualified(
        all.return_type.as_ref().unwrap(),
        "Unit",
        Nullability::NotNull
    ));

    let nullable = method(c, "nullable");
    assert!(is_unqualified(
        &nullable.params[0].type_ref,
        "Int",
        Nullability::Nullable
    ));
    assert!(is_unqualified(
        nullable.return_type.as_ref().unwrap(),
        "Nothing",
        Nullability::Nullable
    ));

    let methods = class(&p.tree, "Methods");
    let f = method(methods, "f");
    let TypeRef::Named {
        name, type_args, ..
    } = &f.params[0].type_ref
    else {
        panic!("expected Continuation parameter");
    };
    assert_eq!(name.as_str(), "Continuation");
    assert!(matches!(
        type_args.as_ref(),
        [TypeRef::Wildcard {
            bound: Some((WildcardBound::Super, inner))
        }] if is_unqualified(inner.as_ref(), "Nothing", Nullability::NotNull)
    ));

    let g = method(methods, "g");
    assert!(is_unqualified(
        g.return_type.as_ref().unwrap(),
        "Unit",
        Nullability::NotNull
    ));

    let h = method(methods, "h");
    assert!(is_unqualified(
        &h.params[0].type_ref,
        "Int",
        Nullability::NotNull
    ));
    assert!(is_unqualified(
        h.return_type.as_ref().unwrap(),
        "Int",
        Nullability::NotNull
    ));

    let map_entry = method(methods, "mapEntry");
    assert!(matches!(
        &map_entry.params[0].type_ref,
        TypeRef::Named { qualifier, name, .. }
            if qualifier.iter().map(Name::as_str).eq(["Map"]) && name.as_str() == "Entry"
    ));
}

#[test]
fn companion_statics_scans_only_companion_appended_members() {
    use std::fmt::Write;

    let mut source = String::new();
    // Many earlier classes with appended members (overloads and getters/setters).
    for i in 0..30 {
        writeln!(
            source,
            "class Earlier{i} {{\n\
                 @JvmOverloads fun f(a: Int = 1, b: Int = 2, c: Int = 3): Int = a + b + c\n\
                 var prop: Int = 0\n\
             }}"
        )
        .unwrap();
    }
    source.push_str("class Target {\n    companion object {\n");
    for i in 0..40 {
        writeln!(
            source,
            "        @JvmStatic @JvmOverloads fun m{i}(a: Int, b: Int = 1, c: Int = 2): Int = a + b + c"
        )
        .unwrap();
    }
    source.push_str("    }\n}\n");

    super::class::reset_companion_appended_scans();
    let p = projection(&source, None);
    let scans = super::class::companion_appended_scans();

    // 40 methods * 2 generated overloads each = 80 appended members in the companion.
    assert_eq!(scans, 80);

    let target = class(&p.tree, "Target");
    let static_m_count = target
        .members
        .iter()
        .filter(|m| {
            matches!(
                m,
                MemberItem::Method(f)
                    if f.name.as_str().starts_with('m') && f.modifiers.contains(Modifiers::STATIC)
            )
        })
        .count();
    // 40 base static methods + 80 static overloads = 120.
    assert_eq!(static_m_count, 120);
}

#[test]
fn outer_type_params_do_not_leak_into_nested_classes_or_companion_statics() {
    let p = projection(
        "class Outer<String, Int> {\n\
             class Nested {\n\
                 fun f(x: Int): String = \"\"\n\
             }\n\
             inner class Inner {\n\
                 fun f(x: Int): String = TODO()\n\
             }\n\
             companion object {\n\
                 @JvmField val label: String = \"\"\n\
                 @JvmStatic fun get(): Int = 1\n\
             }\n\
             fun own(x: Int): String = TODO()\n\
         }\n",
        None,
    );
    let is_java_string = |ty: &TypeRef| {
        matches!(
            ty,
            TypeRef::Named { qualifier, name, .. }
                if name.as_str() == "String"
                    && qualifier.iter().map(Name::as_str).eq(["java", "lang"])
        )
    };
    let is_unqualified = |ty: &TypeRef, expected: &str| {
        matches!(
            ty,
            TypeRef::Named { qualifier, name, .. }
                if qualifier.is_empty() && name.as_str() == expected
        )
    };

    let outer = class(&p.tree, "Outer");
    let nested = outer
        .members
        .iter()
        .find_map(|m| match m {
            MemberItem::Nested(c) if c.name.as_ref().is_some_and(|n| n.as_str() == "Nested") => {
                Some(c)
            }
            _ => None,
        })
        .expect("Nested");
    let inner = outer
        .members
        .iter()
        .find_map(|m| match m {
            MemberItem::Nested(c) if c.name.as_ref().is_some_and(|n| n.as_str() == "Inner") => {
                Some(c)
            }
            _ => None,
        })
        .expect("Inner");

    // Non-inner nested class sees Kotlin builtins `Int` -> `int`, `String` -> `java.lang.String`.
    let nested_f = method(nested, "f");
    assert_eq!(
        nested_f.params[0].type_ref,
        TypeRef::Primitive(PrimitiveType::Int)
    );
    assert!(is_java_string(nested_f.return_type.as_ref().unwrap()));

    // `inner` class inherits outer type parameters `Int` and `String`.
    let inner_f = method(inner, "f");
    assert!(is_unqualified(&inner_f.params[0].type_ref, "Int"));
    assert!(is_unqualified(
        inner_f.return_type.as_ref().unwrap(),
        "String"
    ));

    // Companion statics promoted onto `Outer` do not see `Outer`'s type parameters.
    let label = field(outer, "label");
    assert!(label.modifiers.contains(Modifiers::STATIC));
    assert!(is_java_string(&label.type_ref));

    let get = method(outer, "get");
    assert!(get.modifiers.contains(Modifiers::STATIC));
    assert_eq!(
        get.return_type,
        Some(TypeRef::Primitive(PrimitiveType::Int))
    );

    // `Outer`'s own methods still see `Outer`'s type parameters after nested/companion projection.
    let own = method(outer, "own");
    assert!(is_unqualified(&own.params[0].type_ref, "Int"));
    assert!(is_unqualified(own.return_type.as_ref().unwrap(), "String"));
}
