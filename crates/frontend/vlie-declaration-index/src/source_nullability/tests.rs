// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::TestDb;
use vlie_type_model::Nullability::{self, NotNull, Nullable, Unknown};

use vlie_item_tree::{Item, MemberItem, TypeRef};
use crate::source_declarations;

fn nullability(ty: &TypeRef) -> Nullability {
    let TypeRef::Named { nullable, .. } = ty.unannotated() else {
        panic!("expected a named type: {ty:?}");
    };
    *nullable
}

#[test]
fn annotation_families_use_qualified_names() {
    for (fqn, expected) in [
        ("org.jetbrains.annotations.NotNull", NotNull),
        ("javax.annotation.CheckForNull", Nullable),
        ("androidx.annotation.Nullable", Nullable),
        ("android.support.annotation.NonNull", NotNull),
        ("org.eclipse.jdt.annotation.NonNull", NotNull),
        (
            "org.checkerframework.checker.nullness.qual.Nullable",
            Nullable,
        ),
        ("edu.umd.cs.findbugs.annotations.Nullable", Nullable),
        ("edu.umd.cs.findbugs.annotations.CheckForNull", Nullable),
        ("lombok.NonNull", NotNull),
        ("org.springframework.lang.NonNull", NotNull),
        ("org.jspecify.annotations.Nullable", Nullable),
        ("com.example.Nullable", Unknown),
        ("javax.validation.constraints.NotNull", Unknown),
    ] {
        let (package, name) = fqn.rsplit_once('.').unwrap();
        let mut db = TestDb::new();
        db.add_java(&format!("package {package}; public @interface {name} {{}}"));
        let (file, _) = db.add_java(&format!(
            "import {fqn}; class C {{ \
             @{name} String field; \
             @{fqn} String method(@{name} String p) {{ return p; }} \
             java.util.List<@{name} String> generic; \
             java.util.List<@{fqn} String> qualified; }}"
        ));
        db.seal_workspace();
        let tree = source_declarations(db.db(), file);
        let Item::Class(class) = &tree.items[0] else {
            panic!()
        };
        for member in &class.members {
            match member {
                MemberItem::Field(field) => {
                    let ty = match field.type_ref.unannotated() {
                        TypeRef::Named { type_args, .. } if !type_args.is_empty() => &type_args[0],
                        _ => &field.type_ref,
                    };
                    assert_eq!(nullability(ty), expected, "{fqn}: {}", field.name);
                }
                MemberItem::Method(method) => {
                    assert_eq!(
                        nullability(method.return_type.as_ref().unwrap()),
                        expected,
                        "{fqn}"
                    );
                    assert_eq!(nullability(&method.params[0].type_ref), expected, "{fqn}");
                }
                _ => {}
            }
        }
    }
}

#[test]
fn simple_names_follow_import_scope() {
    let mut db = TestDb::new();
    db.add_java("package androidx.annotation; public @interface Nullable {}");
    db.add_java("package other; public @interface Nullable {}");
    db.add_java("package local; public @interface Nullable {}");
    let cases = [
        (
            "import androidx.annotation.*; class C { @Nullable String field; }",
            Nullable,
        ),
        (
            "package androidx.annotation; class C { @Nullable String field; }",
            Nullable,
        ),
        (
            "package local; import androidx.annotation.*; class C { @Nullable String field; }",
            Unknown,
        ),
        (
            "import androidx.annotation.*; import other.*; class C { @Nullable String field; }",
            Unknown,
        ),
        ("class C { @Nullable String field; }", Unknown),
        (
            "import org.jspecify.annotations.Nullable; class C { @Nullable String field; }",
            Unknown,
        ),
        (
            "class C { @org.jspecify.annotations.Nullable String field; }",
            Unknown,
        ),
        (
            "import androidx.annotation.Nullable; import other.Nullable; \
             class C { @Nullable String field; }",
            Unknown,
        ),
        (
            "import static androidx.annotation.Nullable; class C { @Nullable String field; }",
            Unknown,
        ),
        (
            "import androidx.annotation.Nullable; import static androidx.annotation.Nullable; \
          class C { @Nullable String field; }",
            Unknown,
        ),
        (
            "import androidx.annotation.Nullable; class C { @Nullable String field; \
          @interface Nullable {} }",
            Unknown,
        ),
        (
            "class C { @androidx.annotation.Nullable String field; class androidx {} }",
            Unknown,
        ),
        (
            "package p; class C { @androidx.annotation.Nullable String field; } \
          class androidx {}",
            Unknown,
        ),
    ];
    let files: Vec<_> = cases.iter().map(|(src, _)| db.add_java(src).0).collect();
    db.seal_workspace();
    for ((src, expected), file) in cases.into_iter().zip(files) {
        let tree = source_declarations(db.db(), file);
        let Item::Class(class) = &tree.items[0] else {
            panic!()
        };
        let MemberItem::Field(field) = &class.members[0] else {
            panic!()
        };
        assert_eq!(nullability(&field.type_ref), expected, "{src}");
    }
}

#[test]
fn annotation_resolution_reacts_to_other_files() {
    let mut db = TestDb::new();
    let (annotation, _) = db.add_java("package androidx.annotation; public @interface Nullable {}");
    let (file, _) =
        db.add_java("import androidx.annotation.*; class C { @Nullable String field; }");
    db.seal_workspace();
    let read = |db: &TestDb| {
        let tree = source_declarations(db.db(), file);
        let Item::Class(class) = &tree.items[0] else {
            panic!()
        };
        let MemberItem::Field(field) = &class.members[0] else {
            panic!()
        };
        nullability(&field.type_ref)
    };
    assert_eq!(read(&db), Nullable);
    let raw = vlie_item_tree::queries::item_tree(db.db(), file).clone();
    db.set_file_text(annotation, "package other; public @interface Nullable {}");
    assert_eq!(read(&db), Unknown);
    assert_eq!(&raw, vlie_item_tree::queries::item_tree(db.db(), file));
}

#[test]
fn classified_record_types_reach_synthesized_members() {
    let mut db = TestDb::new();
    db.add_java("package javax.annotation; public @interface CheckForNull {}");
    let (file, _) = db.add_java(
        "import javax.annotation.CheckForNull; \
         record R(@CheckForNull String name, @CheckForNull String... values) {}",
    );
    db.seal_workspace();
    let tree = source_declarations(db.db(), file);
    let Item::Class(class) = &tree.items[0] else {
        panic!()
    };
    assert_eq!(nullability(&class.record_components[0].type_ref), Nullable);
    assert!(matches!(
        class.record_components[1].type_ref.unannotated(),
        TypeRef::Array {
            nullable: Nullable,
            ..
        }
    ));
    for component in &class.record_components {
        assert!(class.members.iter().any(|m| matches!(
            m, MemberItem::Field(f) if f.name == component.name
                && f.type_ref == component.type_ref
        )));
        assert!(class.members.iter().any(|m| matches!(
            m, MemberItem::Method(f) if f.name == component.name
                && f.return_type.as_ref() == Some(&component.type_ref)
        )));
    }
    assert!(
        class.members.iter().any(
            |m| matches!(m, MemberItem::Constructor(c) if c.params == class.record_components)
        )
    );
}

#[test]
fn reextracted_local_declarations_use_the_same_annotation_scope() {
    use vlie_core::Language;
    use vlie_syntax_kind::SyntaxKind;

    let mut db = TestDb::new();
    db.add_java("package javax.annotation; public @interface CheckForNull {}");
    let (file, id) = db.add_java(
        "import javax.annotation.CheckForNull; class Outer { void f() { \
         class Local { @CheckForNull String read() { return null; } } } }",
    );
    db.seal_workspace();
    let parsed = vlie_parse_queries::queries::full_cst(db.db(), file);
    let root = parsed.cst();
    let local = root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::CLASS_DECL)
        .nth(1)
        .unwrap();
    let mut class = vlie_item_tree::class_item_from_node(id, &local, Language::Java).unwrap();
    let return_type = |class: &vlie_item_tree::ClassItem| {
        let MemberItem::Method(method) = &class.members[0] else {
            panic!()
        };
        nullability(method.return_type.as_ref().unwrap())
    };
    assert_eq!(return_type(&class), Unknown);
    super::normalize_java_class_declaration(db.db(), file, &mut class);
    assert_eq!(return_type(&class), Nullable);
    let mut members = vlie_item_tree::class_item_from_node(id, &local, Language::Java)
        .unwrap()
        .members;
    super::normalize_java_member_declarations(db.db(), file, &mut members);
    assert_eq!(members, class.members);
}

#[test]
fn package_private_annotations_require_their_own_package() {
    let mut db = TestDb::new();
    db.add_java("package androidx.annotation; @interface Nullable {}");
    let cases = [
        (
            "import androidx.annotation.*; class C { @Nullable String field; }",
            Unknown,
        ),
        (
            "import androidx.annotation.Nullable; class C { @Nullable String field; }",
            Unknown,
        ),
        (
            "class C { @androidx.annotation.Nullable String field; }",
            Unknown,
        ),
        (
            "package androidx.annotation; class C { @Nullable String field; }",
            Nullable,
        ),
    ];
    let files: Vec<_> = cases.iter().map(|(src, _)| db.add_java(src).0).collect();
    db.seal_workspace();
    for ((src, expected), file) in cases.into_iter().zip(files) {
        let tree = source_declarations(db.db(), file);
        let Item::Class(class) = &tree.items[0] else {
            panic!()
        };
        let MemberItem::Field(field) = &class.members[0] else {
            panic!()
        };
        assert_eq!(nullability(&field.type_ref), expected, "{src}");
    }
}

#[test]
fn type_use_nullability_preserves_position_and_precedence() {
    let mut db = TestDb::new();
    db.add_java("package androidx.annotation; public @interface Nullable {}");
    db.add_java("package org.jetbrains.annotations; public @interface NotNull {}");
    let (file, _) = db.add_java(
        "import androidx.annotation.Nullable; import org.jetbrains.annotations.NotNull; \
         class C { \
             String @Nullable [] dimension; \
             Box<@Nullable Outer.Inner> outer; \
             Box<Outer.@Nullable Inner> inner; \
             @Nullable Outer.@NotNull Inner conflicting; \
         } class Outer { class Inner {} } class Box<T> {}",
    );
    db.seal_workspace();
    let tree = source_declarations(db.db(), file);
    let Item::Class(class) = &tree.items[0] else {
        panic!()
    };
    let field = |name: &str| {
        class
            .members
            .iter()
            .find_map(|member| match member {
                MemberItem::Field(field) if field.name.as_str() == name => Some(&field.type_ref),
                _ => None,
            })
            .unwrap()
    };
    let TypeRef::Array { element, nullable } = field("dimension").unannotated() else {
        panic!()
    };
    assert_eq!(*nullable, Nullable);
    assert_eq!(nullability(element), Unknown);
    for (name, expected, outward) in [("outer", Unknown, 1), ("inner", Nullable, 0)] {
        let TypeRef::Named { type_args, .. } = field(name).unannotated() else {
            panic!()
        };
        let TypeRef::Annotated {
            outward: actual, ..
        } = &type_args[0]
        else {
            panic!()
        };
        assert_eq!(*actual, outward);
        assert_eq!(nullability(&type_args[0]), expected);
    }
    assert_eq!(nullability(field("conflicting")), NotNull);
}

#[test]
fn enum_constant_bodies_normalize_types_in_their_own_scope() {
    let mut db = TestDb::new();
    db.add_java("package androidx.annotation; public @interface Nullable {}");
    let (file, _) = db.add_java(
        "import androidx.annotation.Nullable; enum E { \
           FIRST { @Nullable String field; class Nested { @Nullable String field; } }, \
           SECOND { @Nullable String field; @interface Nullable {} \
                    class Nested { @Nullable String field; } }; \
         }",
    );
    db.seal_workspace();
    let raw = vlie_item_tree::queries::item_tree(db.db(), file);
    let Item::Class(raw_class) = &raw.items[0] else {
        panic!()
    };
    assert!(super::candidates::contains_candidate(raw_class));
    let tree = source_declarations(db.db(), file);
    let Item::Class(class) = &tree.items[0] else {
        panic!()
    };
    for (name, expected) in [("FIRST", Nullable), ("SECOND", Unknown)] {
        let constant = class
            .members
            .iter()
            .find_map(|member| match member {
                MemberItem::EnumConstant(constant) if constant.name.as_str() == name => {
                    Some(constant)
                }
                _ => None,
            })
            .unwrap();
        let MemberItem::Field(field) = &constant.body_members[0] else {
            panic!()
        };
        assert_eq!(nullability(&field.type_ref), expected);
        let nested = constant
            .body_members
            .iter()
            .find_map(|member| match member {
                MemberItem::Nested(class)
                    if class.name.as_ref().is_some_and(|n| n.as_str() == "Nested") =>
                {
                    Some(class)
                }
                _ => None,
            })
            .unwrap();
        let MemberItem::Field(field) = &nested.members[0] else {
            panic!()
        };
        assert_eq!(nullability(&field.type_ref), expected);
    }
}

#[test]
fn files_without_candidates_share_the_raw_tree() {
    let (mut db, file) = TestDb::single_java(
        "class C<T extends Box<@Other String>> { @Other String field; \
         enum E { VALUE { @Deprecated String field; } }; } class Box<T> {}",
    );
    db.seal_workspace();
    let raw = vlie_item_tree::queries::item_tree(db.db(), file);
    let Item::Class(class) = &raw.items[0] else {
        panic!()
    };
    assert!(!super::candidates::contains_candidate(class));
    assert!(std::sync::Arc::ptr_eq(
        raw,
        super::normalized_java_declarations(db.db(), file)
    ));
}

#[test]
fn candidate_scan_finds_type_use_only_and_shares_unmodified_classes() {
    let mut db = TestDb::new();
    db.add_java("package androidx.annotation; public @interface Nullable {}");
    let (file, _) = db.add_java(
        "import androidx.annotation.Nullable; class Plain { String field; } \
         class C<T extends Box<@Nullable String>> {} class Box<X> {}",
    );
    db.seal_workspace();
    let raw = vlie_item_tree::queries::item_tree(db.db(), file);
    let normalized = super::normalized_java_declarations(db.db(), file);
    let (Item::Class(plain), Item::Class(same)) = (&raw.items[0], &normalized.items[0]) else {
        panic!()
    };
    assert!(std::sync::Arc::ptr_eq(plain, same));
    let Item::Class(class) = &normalized.items[1] else {
        panic!()
    };
    let TypeRef::Named { type_args, .. } = class.type_params[0].bounds[0].unannotated() else {
        panic!()
    };
    assert_eq!(nullability(&type_args[0]), Nullable);
}

#[test]
fn import_module_nullability_annotation_is_recognized() {
    use vlie_core::Language;

    let mut db = TestDb::new();
    db.add_file_at(
        "/w/nullmod/module-info.java",
        "module nullness.api { exports org.jspecify.annotations; }",
        Language::Java,
    );
    db.add_file_at(
        "/w/nullmod/org/jspecify/annotations/Nullable.java",
        "package org.jspecify.annotations; public @interface Nullable {}",
        Language::Java,
    );
    db.add_file_at(
        "/w/other/other/Nullable.java",
        "package other; public @interface Nullable {}",
        Language::Java,
    );
    let (file, _) = db.add_file_at(
        "/w/app/Use.java",
        "import module nullness.api; \
         class Use { \
             @Nullable String field; \
             @Nullable String method(@Nullable String p) { return p; } \
         }",
        Language::Java,
    );
    let (shadowed_by_star, _) = db.add_file_at(
        "/w/app/Shadowed.java",
        "import module nullness.api; \
         import other.*; \
         class Shadowed { @Nullable String field; }",
        Language::Java,
    );
    db.seal_workspace();

    let tree = source_declarations(db.db(), file);
    let Item::Class(class) = &tree.items[0] else {
        panic!("expected Use class");
    };
    let MemberItem::Field(field) = &class.members[0] else {
        panic!("expected field");
    };
    let MemberItem::Method(method) = &class.members[1] else {
        panic!("expected method");
    };
    assert_eq!(nullability(&field.type_ref), Nullable);
    assert_eq!(nullability(method.return_type.as_ref().unwrap()), Nullable);
    assert_eq!(nullability(&method.params[0].type_ref), Nullable);

    let shadowed_tree = source_declarations(db.db(), shadowed_by_star);
    let Item::Class(shadowed_class) = &shadowed_tree.items[0] else {
        panic!("expected Shadowed class");
    };
    let MemberItem::Field(shadowed_field) = &shadowed_class.members[0] else {
        panic!("expected field");
    };
    assert_eq!(nullability(&shadowed_field.type_ref), Unknown);
}

#[test]
fn java_nullability_three_state_method_field_and_param() {
    let mut db = TestDb::new();
    db.add_java("package androidx.annotation; public @interface Nullable {}");
    db.add_java("package androidx.annotation; public @interface NonNull {}");
    let (file, _) = db.add_java(
        r#"
            package test;
            import androidx.annotation.Nullable;
            import androidx.annotation.NonNull;
            class Box {
                String unannotated;
                @Nullable String nullable;
                @NonNull String nonNull;

                String getUnannotated() { return unannotated; }
                @Nullable String getNullable() { return nullable; }
                @NonNull String getNonNull() { return nonNull; }

                void m(String p, @Nullable String pn, @NonNull String pnn) {}
            }
        "#,
    );
    db.seal_workspace();

    // The raw tree preserves written annotations without resolving them.
    // The shared declaration view classifies their resolved names.
    for (tree, nullable, non_null) in [
        (vlie_item_tree::queries::item_tree(db.db(), file), Unknown, Unknown),
        (source_declarations(db.db(), file), Nullable, NotNull),
    ] {
        let Item::Class(class) = &tree.items[0] else {
            panic!("expected a class item");
        };
        let mut fields = Vec::new();
        let mut returns = Vec::new();
        let mut params = Vec::new();
        for member in &class.members {
            match member {
                MemberItem::Field(field) => {
                    fields.push((field.name.as_str(), nullability(&field.type_ref)));
                }
                MemberItem::Method(method) if method.name.as_str() == "m" => {
                    params.extend(
                        method
                            .params
                            .iter()
                            .map(|param| (param.name.as_str(), nullability(&param.type_ref))),
                    );
                }
                MemberItem::Method(method) => {
                    returns.push((
                        method.name.as_str(),
                        nullability(method.return_type.as_ref().unwrap()),
                    ));
                }
                _ => {}
            }
        }
        assert_eq!(
            fields,
            [
                ("unannotated", Unknown),
                ("nullable", nullable),
                ("nonNull", non_null)
            ]
        );
        assert_eq!(
            returns,
            [
                ("getUnannotated", Unknown),
                ("getNullable", nullable),
                ("getNonNull", non_null)
            ]
        );
        assert_eq!(
            params,
            [("p", Unknown), ("pn", nullable), ("pnn", non_null)]
        );
    }
}
