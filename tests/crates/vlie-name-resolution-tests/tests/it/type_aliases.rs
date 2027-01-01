// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for the shared Kotlin classifier lookup between typealias identity
//! and right-hand-side expansion, cross-file / main-vs-test declaring-scope
//! resolution, malformed inputs, and incremental updates.

use std::collections::BTreeMap;

use vlie_declaration_index::{resolve_type_id_from, type_decl};
use vlie_declaration_types::SupertypeTypeArg;
use vlie_declarations_kotlin::{
    AliasError, ClassifierLookup, ClassifierScope, ExpandedAliasType, ExpandedTypeArg,
    alias_on_cycle, aliased_type, class_and_enclosing, expand_enclosing_type_alias,
    expand_type_alias, expand_type_alias_loc_resolved, expanded_alias_decl,
    lookup_kotlin_classifier, type_alias_in_scope, type_alias_named, value_of_ambiguous_classifier,
};
use vlie_item_tree::{Name, TypeRef};
use vlie_salsa::{Compilation, CompilationId, Db, FileCompilations, FileId, Language, TestDb};
use vlie_type_model::Nullability;

// Links `vlie_resolve`'s `DeclarationResolver` submission into this test binary.
use vlie_name_resolution as _;

fn fqn_string(ty: &TypeRef) -> String {
    match ty {
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            nullable,
            ..
        } => {
            let mut out: String = qualifier
                .iter()
                .map(Name::as_str)
                .chain([name.as_str()])
                .collect::<Vec<_>>()
                .join(".");
            if !type_args.is_empty() {
                out.push('<');
                for (i, arg) in type_args.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(&fqn_string(arg));
                }
                out.push('>');
            }
            if *nullable == Nullability::Nullable {
                out.push('?');
            }
            out
        }
        TypeRef::Error => "<error>".to_string(),
        other => format!("{other:?}"),
    }
}

fn named(qualifier: &[&str], name: &str, args: Vec<TypeRef>) -> TypeRef {
    TypeRef::Named {
        qualifier: qualifier.iter().map(|s| Name::new(*s)).collect(),
        name: Name::new(name),
        type_args: args.into_boxed_slice(),
        qualifier_args: Box::default(),
        nullable: Nullability::NotNull,
    }
}

/// An alias used from another file resolves its right-hand side in its
/// declaring scope: renamed imports, star imports, default imports, qualified
/// names, nested and inherited member types, and shadowing type parameters.
#[test]
fn alias_resolves_rhs_in_declaring_scope_across_files() {
    let mut db = TestDb::new();
    db.add_file_at(
        "dep/Targets.kt",
        "package dep\nclass RenamedTarget\nclass StarTarget\nclass QualTarget\n",
        Language::Kotlin,
    );
    db.add_file_at(
        "base/Base.kt",
        "package base\nopen class Base { class InheritedMember }\n\
         interface Iface { class IfaceMember }\n",
        Language::Kotlin,
    );
    db.add_file_at(
        "decl/Aliases.kt",
        r#"package decl
import dep.RenamedTarget as RT
import dep.*
import base.Base
import base.Iface

class Box<T>
class ShadowedParam

typealias ViaRenamed = RT
typealias ViaStar = StarTarget
typealias ViaDefault = String
typealias ViaQualified = dep.QualTarget
typealias ViaParam<ShadowedParam> = Box<ShadowedParam>

class Sub : Base(), Iface {
    class LocalNested
    companion object {
        class CompNested
    }
    typealias ViaNested = LocalNested
    typealias ViaComp = CompNested
    typealias ViaInherited = InheritedMember
    typealias ViaIface = IfaceMember
}
"#,
        Language::Kotlin,
    );
    // Use-site file in a different package with conflicting local classes of
    // the exact same simple names to prove declaring-scope resolution.
    let (_, use_file) = db.add_file_at(
        "user/Use.kt",
        r#"package user
import decl.ViaRenamed
import decl.ViaStar
import decl.ViaDefault
import decl.ViaQualified
import decl.ViaParam
import decl.Sub

class RT
class StarTarget
class String
class LocalNested
class InheritedMember
class Arg
"#,
        Language::Kotlin,
    );
    db.seal_workspace();

    let expand = |q: &[&str], n: &str, args: Vec<TypeRef>| {
        let expanded = expand_type_alias(db.db(), use_file, &named(q, n, args))
            .unwrap_or_else(|| panic!("expected alias {q:?}.{n} to expand"));
        fqn_string(&expanded)
    };

    assert_eq!(expand(&[], "ViaRenamed", vec![]), "dep.RenamedTarget");
    assert_eq!(expand(&[], "ViaStar", vec![]), "dep.StarTarget");
    assert_eq!(expand(&[], "ViaDefault", vec![]), "kotlin.String");
    assert_eq!(expand(&[], "ViaQualified", vec![]), "dep.QualTarget");
    assert_eq!(
        expand(&[], "ViaParam", vec![named(&[], "Arg", vec![])]),
        "decl.Box<Arg>"
    );

    // Member aliases accessed via qualified name from another file.
    assert_eq!(
        expand(&["Sub"], "ViaNested", vec![]),
        "decl.Sub.LocalNested"
    );
    assert_eq!(
        expand(&["Sub"], "ViaComp", vec![]),
        "decl.Sub.Companion.CompNested"
    );
    assert_eq!(
        expand(&["Sub"], "ViaInherited", vec![]),
        "base.Base.InheritedMember"
    );
    // Interfaces pass no nested classifiers on to implementing classes in Kotlin.
    assert_eq!(expand(&["Sub"], "ViaIface", vec![]), "<error>");
}

/// A class sees the private and protected classifiers of its own companion
/// object, and a subclass or a name in the companion's own header doesn't.
/// kotlinc 2.4.20 agrees.
#[test]
fn a_class_sees_the_hidden_classifiers_of_its_companion() {
    let mut db = TestDb::new();
    let (_, file) = db.add_file_at(
        "p/Outer.kt",
        r#"package p
open class Outer {
    class In
    companion object {
        private class Hidden
        private typealias PrivateAlias = Int
        protected typealias ProtectedAlias = Hidden
    }
}
class Sub : Outer()
"#,
        Language::Kotlin,
    );
    db.seal_workspace();
    let db = db.db();
    let class = |name: &str| resolve_type_id_from(db, file, "p", name).expect(name);
    let outer = class("Outer");
    let nested = |name: &str| {
        vlie_declaration_index::declared_nested_type_id_in(
            db,
            vlie_declaration_index::ClassViewKey::of_file(db, file),
            outer,
            name,
        )
        .expect(name)
    };
    let companion = nested("Companion");
    let lookup = |enclosing: &[_], header, name: &str| {
        let scope = ClassifierScope {
            file,
            enclosing,
            type_params: &[],
            header,
            type_parameters: vlie_declaration_index::TypeParameterScope::Captured,
        };
        lookup_kotlin_classifier(db, scope, &[], &Name::new(name))
    };

    for name in ["Hidden", "PrivateAlias", "ProtectedAlias"] {
        for around in [outer, nested("In")] {
            let found = lookup(&class_and_enclosing(db, around), None, name);
            assert_ne!(found, ClassifierLookup::Unresolved, "{name}");
        }
        assert_eq!(
            lookup(&class_and_enclosing(db, class("Sub")), None, name),
            ClassifierLookup::Unresolved,
            "{name}"
        );
        assert_eq!(
            lookup(&[outer], Some(companion), name),
            ClassifierLookup::Unresolved,
            "{name}"
        );
    }
}

/// An alias declared in `main` and referenced from `test` resolves its RHS in
/// `main`'s compilation view, never picking up a test-only class of the same
/// name.
#[test]
fn main_alias_used_from_test_view_resolves_in_main_scope() {
    let mut db = TestDb::new();
    let (_, main_target) = db.add_file_at(
        "src/main/kotlin/p/Item.kt",
        "package p\nclass Item\n",
        Language::Kotlin,
    );
    let (_, main_alias) = db.add_file_at(
        "src/main/kotlin/p/Aliases.kt",
        "package p\nimport other.*\ntypealias MainAlias = Item\ntypealias StarAlias = OnlyInMain\n",
        Language::Kotlin,
    );
    let (_, main_other) = db.add_file_at(
        "src/main/kotlin/other/MainOnly.kt",
        "package other\nclass OnlyInMain\n",
        Language::Kotlin,
    );
    let (_, test_shadow) = db.add_file_at(
        "src/test/kotlin/other/TestShadow.kt",
        "package other\nclass OnlyInMain\n",
        Language::Kotlin,
    );
    let (_, test_use) = db.add_file_at(
        "src/test/kotlin/testpkg/Use.kt",
        "package testpkg\nimport p.MainAlias\nimport p.StarAlias\n",
        Language::Kotlin,
    );
    db.seal_workspace();

    let main_id = CompilationId {
        module: "app".into(),
        name: "main".into(),
    };
    let test_id = CompilationId {
        module: "app".into(),
        name: "test".into(),
    };
    let files = BTreeMap::from([
        (main_target, main_id.clone()),
        (main_alias, main_id.clone()),
        (main_other, main_id.clone()),
        (test_shadow, test_id.clone()),
        (test_use, test_id.clone()),
    ]);
    let comps = BTreeMap::from([
        (main_id.clone(), Compilation::default()),
        (
            test_id,
            Compilation {
                depends_on: vec![main_id.clone()],
                friend_compilations: vec![main_id],
                ..Default::default()
            },
        ),
    ]);
    let table = FileCompilations::builder(files, comps).new(db.db());
    db.db_mut().set_file_compilations(table);

    let loc = type_alias_named(db.db(), test_use, &named(&[], "StarAlias", vec![]))
        .expect("test view sees main alias");
    let rhs = aliased_type(db.db(), test_use, loc).expect("expanded RHS");
    assert_eq!(fqn_string(&rhs), "other.OnlyInMain");

    // Verify the shared lookup in `main_alias` resolved `OnlyInMain` to
    // `main_other`, NOT `test_shadow`.
    let scope = ClassifierScope {
        file: main_alias,
        enclosing: &[],
        type_params: &[],
        header: None,
        type_parameters: vlie_declaration_index::TypeParameterScope::Captured,
    };
    let resolved = lookup_kotlin_classifier(db.db(), scope, &[], &Name::new("OnlyInMain"));
    let Some(tid) = resolved.as_class() else {
        panic!("expected class, got {resolved:?}");
    };
    assert_eq!(
        tid.origin(db.db()),
        vlie_salsa::DeclOrigin::Source(main_other)
    );

    let main_loc = type_alias_named(db.db(), test_use, &named(&[], "MainAlias", vec![]))
        .expect("test view sees MainAlias");
    let main_rhs = aliased_type(db.db(), test_use, main_loc).expect("expanded MainAlias");
    assert_eq!(fqn_string(&main_rhs), "p.Item");
}

/// Star imports are one scope. A qualified name takes the class of the scope
/// that has the whole name, an import that renames a class takes it out of the
/// scope, and as a value the name reads the only class that has one.
#[test]
fn star_imported_classifiers_share_one_scope() {
    let mut db = TestDb::new();
    db.add_file_at(
        "a/A.kt",
        "package a\nclass Outer { class OnlyA; class Both }\nclass Renamed\nobject Value\nobject Two\n",
        Language::Kotlin,
    );
    db.add_file_at(
        "b/B.kt",
        "package b\nclass Outer { class OnlyB; class Both }\nclass Renamed\nclass Value\nobject Two\n",
        Language::Kotlin,
    );
    let (_, file) = db.add_file_at(
        "p/Main.kt",
        "package p\nimport a.*\nimport b.*\nimport a.Renamed as First\n",
        Language::Kotlin,
    );
    db.seal_workspace();
    let db = db.db();
    let class = |package: &str, name: &str| resolve_type_id_from(db, file, package, name);
    let lookup = |qualifier: &[&str], name: &str| {
        let scope = ClassifierScope {
            file,
            enclosing: &[],
            type_params: &[],
            header: None,
            type_parameters: vlie_declaration_index::TypeParameterScope::Captured,
        };
        let qualifier: Vec<Name> = qualifier.iter().copied().map(Name::new).collect();
        lookup_kotlin_classifier(db, scope, &qualifier, &Name::new(name))
    };

    for (name, package) in [("OnlyA", "a"), ("OnlyB", "b")] {
        let found = lookup(&["Outer"], name).as_class().expect(name);
        assert_eq!(found.fqn(db).package, package, "{name}");
    }
    assert_eq!(lookup(&["Outer"], "Both"), ClassifierLookup::Ambiguous);
    assert_eq!(lookup(&["Outer"], "None"), ClassifierLookup::Unresolved);

    assert_eq!(lookup(&[], "Renamed").as_class(), class("b", "Renamed"));
    assert_eq!(lookup(&[], "First").as_class(), class("a", "Renamed"));

    assert_eq!(lookup(&[], "Value"), ClassifierLookup::Ambiguous);
    assert_eq!(
        value_of_ambiguous_classifier(db, file, "Value"),
        class("a", "Value")
    );
    assert_eq!(value_of_ambiguous_classifier(db, file, "Two"), None);
}

/// Alias identity and alias expansion share the same classifier precedence:
/// an enclosing nested class or type parameter shadows a file-level alias,
/// while an enclosing member alias shadows an outer class or file classifier,
/// and ambiguous star imports halt fallback rather than silently picking one.
#[test]
fn identity_and_expansion_agree_on_shadowing_and_ambiguity() {
    let mut db = TestDb::new();
    db.add_file_at("a/Dup.kt", "package a\nclass Dup\n", Language::Kotlin);
    db.add_file_at("b/Dup.kt", "package b\nclass Dup\n", Language::Kotlin);
    db.add_file_at(
        "a/AliasDup.kt",
        "package a\ntypealias BothAlias = Int\n",
        Language::Kotlin,
    );
    db.add_file_at(
        "b/AliasDup.kt",
        "package b\ntypealias BothAlias = String\n",
        Language::Kotlin,
    );
    let (_, file) = db.add_file_at(
        "p/Main.kt",
        r#"package p
import a.*
import b.*

typealias Shadow = String

class Enclosing<T> {
    class Shadow
    typealias UseShadow = Shadow
    typealias UseParam = T
    typealias UseAmbig = Dup
    typealias UseMissing = NoSuchClass
    typealias UseAmbigAlias = BothAlias
}
"#,
        Language::Kotlin,
    );
    db.seal_workspace();

    let enclosing_id = resolve_type_id_from(db.db(), file, "p", "Enclosing").expect("Enclosing");
    let enclosing = class_and_enclosing(db.db(), enclosing_id);

    // Inside `Enclosing`, `Shadow` is the nested class `p.Enclosing.Shadow`,
    // NOT the file-level `typealias Shadow = String`. Both identity and
    // expansion must agree.
    assert!(
        type_alias_in_scope(db.db(), file, &enclosing, &named(&[], "Shadow", vec![])).is_none()
    );
    let expanded_shadow =
        expand_enclosing_type_alias(db.db(), file, &enclosing, &named(&[], "UseShadow", vec![]))
            .expect("UseShadow expands");
    assert_eq!(fqn_string(&expanded_shadow), "p.Enclosing.Shadow");

    // A class body sees its enclosing type parameter. A nested typealias
    // RHS is static and cannot capture it.
    let parameter_scope = ClassifierScope {
        file,
        enclosing: &enclosing,
        type_params: &[],
        header: None,
        type_parameters: vlie_declaration_index::TypeParameterScope::Captured,
    };
    assert!(matches!(
        lookup_kotlin_classifier(db.db(), parameter_scope, &[], &Name::new("T")),
        ClassifierLookup::EnclosingTypeParam { owner, index: 0 } if owner == enclosing_id
    ));
    let expanded_param =
        expand_enclosing_type_alias(db.db(), file, &enclosing, &named(&[], "UseParam", vec![]))
            .expect("UseParam expands");
    assert_eq!(fqn_string(&expanded_param), "<error>");

    // Ambiguous star imports yield Ambiguous in lookup, None for alias
    // identity, and Error in expansion.
    let scope = ClassifierScope {
        file,
        enclosing: &[],
        type_params: &[],
        header: None,
        type_parameters: vlie_declaration_index::TypeParameterScope::Captured,
    };
    assert_eq!(
        lookup_kotlin_classifier(db.db(), scope, &[], &Name::new("Dup")),
        ClassifierLookup::Ambiguous
    );
    assert_eq!(
        lookup_kotlin_classifier(db.db(), scope, &[], &Name::new("BothAlias")),
        ClassifierLookup::Ambiguous
    );
    assert!(type_alias_named(db.db(), file, &named(&[], "BothAlias", vec![])).is_none());

    let expanded_ambig =
        expand_enclosing_type_alias(db.db(), file, &enclosing, &named(&[], "UseAmbig", vec![]))
            .expect("UseAmbig expands");
    assert_eq!(fqn_string(&expanded_ambig), "<error>");

    let expanded_missing =
        expand_enclosing_type_alias(db.db(), file, &enclosing, &named(&[], "UseMissing", vec![]))
            .expect("UseMissing expands");
    assert_eq!(fqn_string(&expanded_missing), "<error>");

    let expanded_ambig_alias = expand_enclosing_type_alias(
        db.db(),
        file,
        &enclosing,
        &named(&[], "UseAmbigAlias", vec![]),
    )
    .expect("UseAmbigAlias expands");
    assert_eq!(fqn_string(&expanded_ambig_alias), "<error>");
}

/// Sibling check: `decl_provider::expand_alias_in` (via `supertype_type_args`)
/// shares the same lookup, so an enclosing nested class shadows a file alias
/// in supertype type arguments.
#[test]
fn supertype_type_args_respect_shared_alias_shadowing() {
    let mut db = TestDb::new();
    let (_, file) = db.add_file_at(
        "p/Sub.kt",
        r#"package p
open class Generic<T>
class GlobalOther
typealias Node = GlobalOther

class Outer {
    class Node
    class Child : Generic<Node>()
}
"#,
        Language::Kotlin,
    );
    db.seal_workspace();

    let generic = resolve_type_id_from(db.db(), file, "p", "Generic").expect("Generic");
    let outer = resolve_type_id_from(db.db(), file, "p", "Outer").expect("Outer");
    let view = vlie_declaration_index::ClassViewKey::of_file(db.db(), file);
    let child = vlie_declaration_index::declared_nested_type_id_in(db.db(), view, outer, "Child")
        .expect("Outer.Child");
    let outer_node =
        vlie_declaration_index::declared_nested_type_id_in(db.db(), view, outer, "Node")
            .expect("Outer.Node");

    let args = type_decl(db.db(), child).supertype_type_args(db.db(), generic);
    assert_eq!(args.len(), 1);
    let arg = match &args[0] {
        SupertypeTypeArg::Stated { ty, .. } => ty.as_ref(),
        other => other,
    };
    assert!(
        matches!(arg, SupertypeTypeArg::Concrete(tid, _, _) if *tid == outer_node),
        "expected Outer.Node, got {args:?}"
    );
}

fn observe_alias_expansions(db: &dyn Db, use_file: FileId) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (q, n) in [(&[][..], "FromImport"), (&["Host"][..], "FromNested")] {
        let expanded = expand_type_alias(db, use_file, &named(q, n, vec![]))
            .map(|ty| fqn_string(&ty))
            .unwrap_or_else(|| "<none>".to_string());
        out.push((format!("{q:?}.{n}"), expanded));
    }
    out
}

/// Incremental test: editing an import or a nested type used by a typealias
/// yields the exact same expansion as a fresh database built on the edited
/// sources.
#[test]
fn incremental_edit_to_import_or_nested_type_matches_fresh_db() {
    let dep_a = "package a\nclass Target\n";
    let dep_b = "package b\nclass Target\n";
    let decl_v1 = r#"package decl
import a.Target

class Host {
    class Member
    typealias FromNested = Member
}

typealias FromImport = Target
"#;
    let decl_v2 = r#"package decl
import b.Target

class Host {
    class Member
    typealias FromNested = Member
}

typealias FromImport = Target
"#;
    let decl_v3 = r#"package decl
import b.Target

class Host {
    typealias FromNested = Target
}

typealias FromImport = Target
"#;
    let use_src = "package user\nimport decl.FromImport\nimport decl.Host\n";

    let fresh = |decl_src: &str| {
        let mut db = TestDb::new();
        db.add_file_at("a/Target.kt", dep_a, Language::Kotlin);
        db.add_file_at("b/Target.kt", dep_b, Language::Kotlin);
        db.add_file_at("decl/Aliases.kt", decl_src, Language::Kotlin);
        let (_, use_file) = db.add_file_at("user/Use.kt", use_src, Language::Kotlin);
        db.seal_workspace();
        observe_alias_expansions(db.db(), use_file)
    };

    let mut inc = TestDb::new();
    inc.add_file_at("a/Target.kt", dep_a, Language::Kotlin);
    inc.add_file_at("b/Target.kt", dep_b, Language::Kotlin);
    let (decl_sf, _) = inc.add_file_at("decl/Aliases.kt", decl_v1, Language::Kotlin);
    let (_, use_file) = inc.add_file_at("user/Use.kt", use_src, Language::Kotlin);
    inc.seal_workspace();

    let v1_inc = observe_alias_expansions(inc.db(), use_file);
    assert_eq!(v1_inc, fresh(decl_v1));
    assert_eq!(v1_inc[0].1, "a.Target");
    assert_eq!(v1_inc[1].1, "decl.Host.Member");

    // Edit 1: change import from `a.Target` to `b.Target`.
    inc.set_file_text(decl_sf, decl_v2);
    let v2_inc = observe_alias_expansions(inc.db(), use_file);
    assert_eq!(v2_inc, fresh(decl_v2));
    assert_eq!(v2_inc[0].1, "b.Target");
    assert_eq!(v2_inc[1].1, "decl.Host.Member");

    // Edit 2: remove nested class `Member` and change member alias RHS to `Target`.
    inc.set_file_text(decl_sf, decl_v3);
    let v3_inc = observe_alias_expansions(inc.db(), use_file);
    assert_eq!(v3_inc, fresh(decl_v3));
    assert_eq!(v3_inc[0].1, "b.Target");
    assert_eq!(v3_inc[1].1, "b.Target");
}

/// Qualified inner-class aliases retain resolved class and enclosing
/// identities and type arguments across written qualifiers, renamed imports,
/// qualified names, generic alias forwarding, and implicit enclosing
/// arguments inherited from generic supertypes.
#[test]
fn inner_class_alias_retains_written_renamed_qualified_and_implicit_enclosing_args() {
    let mut db = TestDb::new();
    let (_, dep_file) = db.add_file_at(
        "dep/Outer.kt",
        r#"package dep
open class Outer<T> {
    inner class Inner<U>
}
open class Mid<X> : Outer<List<X>>()
"#,
        Language::Kotlin,
    );
    let (_, decl_file) = db.add_file_at(
        "decl/InnerAliases.kt",
        r#"package decl
import dep.Outer
import dep.Outer as RenamedOuter
import dep.Mid

typealias Written = Outer<String>.Inner<Int>
typealias ViaRenamed = RenamedOuter<String>.Inner<Int>?
typealias ViaQualified = dep.Outer<String>.Inner<Int>
typealias GenericInner<A, B> = Outer<A>.Inner<B>
typealias AppliedGeneric = GenericInner<String, Int>
typealias ThroughSubQual = Mid<String>.Inner<Int>

class Sub : Outer<String>() {
    typealias ImplicitInherited = Inner<Int>
}

class DeepSub : Mid<String>() {
    typealias MultiLevelInherited = Inner<Int>
}

class Malformed {
    typealias MissingOuter = NoSuch<String>.Inner<Int>
}
"#,
        Language::Kotlin,
    );
    db.seal_workspace();

    let outer_id = resolve_type_id_from(db.db(), dep_file, "dep", "Outer").expect("dep.Outer");
    let view = vlie_declaration_index::ClassViewKey::of_file(db.db(), dep_file);
    let inner_id =
        vlie_declaration_index::declared_nested_type_id_in(db.db(), view, outer_id, "Inner")
            .expect("Inner");
    let string_id =
        vlie_declaration_index::kotlin_builtin_type_id_from(db.db(), decl_file, "String")
            .expect("String");
    let int_id = vlie_declaration_index::kotlin_builtin_type_id_from(db.db(), decl_file, "Int")
        .expect("Int");

    let assert_outer_string_inner_int = |body: &ExpandedAliasType<'_>,
                                         expected_nullability: Nullability,
                                         label: &str| {
        let ExpandedAliasType::Class {
            type_id,
            args,
            outer,
            nullable,
        } = body
        else {
            panic!("{label}: expected Class, got {body:?}");
        };
        assert_eq!(*type_id, inner_id, "{label}: inner class id");
        assert_eq!(*nullable, expected_nullability, "{label}: nullability");
        assert!(
            matches!(
                args.as_ref(),
                [ExpandedTypeArg::Invariant(a)]
                    if matches!(a.as_ref(), ExpandedAliasType::Class { type_id, .. } if *type_id == int_id)
            ),
            "{label}: expected Inner<Int>, got {args:?}"
        );
        let Some(outer_ty) = outer else {
            panic!("{label}: expected resolved enclosing type");
        };
        let ExpandedAliasType::Class {
            type_id: o_id,
            args: o_args,
            outer: o_outer,
            ..
        } = outer_ty.as_ref()
        else {
            panic!("{label}: expected outer Class, got {outer_ty:?}");
        };
        assert_eq!(*o_id, outer_id, "{label}: outer class id");
        assert!(o_outer.is_none(), "{label}: outer has no enclosing");
        assert!(
            matches!(
                o_args.as_ref(),
                [ExpandedTypeArg::Invariant(a)]
                    if matches!(a.as_ref(), ExpandedAliasType::Class { type_id, .. } if *type_id == string_id)
            ),
            "{label}: expected Outer<String>, got {o_args:?}"
        );
    };

    // Top-level aliases: Written, ViaRenamed, ViaQualified, AppliedGeneric.
    for (alias_name, nullability) in [
        ("Written", Nullability::NotNull),
        ("ViaRenamed", Nullability::Nullable),
        ("ViaQualified", Nullability::NotNull),
        ("AppliedGeneric", Nullability::NotNull),
    ] {
        let loc = type_alias_named(db.db(), decl_file, &named(&[], alias_name, vec![]))
            .unwrap_or_else(|| panic!("alias {alias_name}"));
        let resolved = expanded_alias_decl(db.db(), decl_file, loc).expect("expanded");
        assert_outer_string_inner_int(&resolved.body, nullability, alias_name);

        // Existing `TypeRef` projection preserves `qualifier_args`.
        let projected = aliased_type(db.db(), decl_file, loc).expect("projected TypeRef");
        let TypeRef::Named {
            qualifier,
            name,
            qualifier_args,
            type_args,
            nullable,
        } = projected
        else {
            panic!("{alias_name}: expected Named projection");
        };
        assert_eq!(qualifier.as_ref(), [Name::new("dep"), Name::new("Outer")]);
        assert_eq!(name.as_str(), "Inner");
        assert_eq!(nullable, nullability);
        assert_eq!(type_args.len(), 1);
        assert_eq!(qualifier_args.len(), 2);
        assert!(qualifier_args[0].is_empty());
        assert_eq!(fqn_string(&qualifier_args[1][0]), "kotlin.String");
    }

    // `GenericInner<A, B>` retains its remaining lexical parameters in both
    // `outer` and `args`, and substituting them yields `Outer<String>.Inner<Int>`.
    let gen_loc = type_alias_named(db.db(), decl_file, &named(&[], "GenericInner", vec![]))
        .expect("GenericInner");
    let gen_decl = expanded_alias_decl(db.db(), decl_file, gen_loc).expect("gen_decl");
    assert_eq!(&*gen_decl.type_params, [Name::new("A"), Name::new("B")]);
    let subst = expand_type_alias_loc_resolved(
        db.db(),
        decl_file,
        gen_loc,
        &[
            ExpandedTypeArg::Invariant(std::sync::Arc::new(ExpandedAliasType::Class {
                type_id: string_id,
                args: std::sync::Arc::from([]),
                outer: None,
                nullable: Nullability::NotNull,
            })),
            ExpandedTypeArg::Invariant(std::sync::Arc::new(ExpandedAliasType::Class {
                type_id: int_id,
                args: std::sync::Arc::from([]),
                outer: None,
                nullable: Nullability::NotNull,
            })),
        ],
        Nullability::Nullable,
    )
    .expect("substituted");
    assert_outer_string_inner_int(&subst, Nullability::Nullable, "GenericInner substituted");

    // Implicit enclosing type of an inner class inherited from `Outer<String>`.
    let sub_id = resolve_type_id_from(db.db(), decl_file, "decl", "Sub").expect("Sub");
    let sub_enclosing = class_and_enclosing(db.db(), sub_id);
    let imp_loc = type_alias_in_scope(
        db.db(),
        decl_file,
        &sub_enclosing,
        &named(&[], "ImplicitInherited", vec![]),
    )
    .expect("ImplicitInherited");
    let imp_decl = expanded_alias_decl(db.db(), decl_file, imp_loc).expect("imp_decl");
    assert_outer_string_inner_int(&imp_decl.body, Nullability::NotNull, "ImplicitInherited");

    // Multi-level inheritance (`DeepSub : Mid<String>`, `Mid<X> : Outer<List<X>>`)
    // and written subclass qualifier (`Mid<String>.Inner<Int>`) both lift to
    // `Outer<List<String>>.Inner<Int>`.
    let deep_id = resolve_type_id_from(db.db(), decl_file, "decl", "DeepSub").expect("DeepSub");
    let deep_enclosing = class_and_enclosing(db.db(), deep_id);
    let deep_loc = type_alias_in_scope(
        db.db(),
        decl_file,
        &deep_enclosing,
        &named(&[], "MultiLevelInherited", vec![]),
    )
    .expect("MultiLevelInherited");
    let sub_qual_loc = type_alias_named(db.db(), decl_file, &named(&[], "ThroughSubQual", vec![]))
        .expect("ThroughSubQual");

    for (label, loc) in [
        ("MultiLevelInherited", deep_loc),
        ("ThroughSubQual", sub_qual_loc),
    ] {
        let resolved = expanded_alias_decl(db.db(), decl_file, loc).expect(label);
        let ExpandedAliasType::Class {
            type_id,
            outer: Some(outer_ty),
            ..
        } = resolved.body.as_ref()
        else {
            panic!(
                "{label}: expected inner Class with outer, got {:?}",
                resolved.body
            );
        };
        assert_eq!(*type_id, inner_id, "{label}");
        let ExpandedAliasType::Class {
            type_id: o_id,
            args: o_args,
            ..
        } = outer_ty.as_ref()
        else {
            panic!("{label}: expected outer Class");
        };
        assert_eq!(*o_id, outer_id, "{label}");
        assert!(
            matches!(
                o_args.as_ref(),
                [ExpandedTypeArg::Invariant(list_ty)]
                    if matches!(list_ty.as_ref(), ExpandedAliasType::Class { type_id, args, .. }
                        if type_id.fqn(db.db()).class_path.as_ref() == ["List"]
                        && matches!(args.as_ref(), [ExpandedTypeArg::Invariant(elem)]
                            if matches!(elem.as_ref(), ExpandedAliasType::Class { type_id, .. } if *type_id == string_id)))
            ),
            "{label}: expected Outer<List<String>>, got {o_args:?}"
        );
    }

    // Malformed inner-class qualifier resolves cleanly to `AliasError::Unresolved`.
    let mal_id = resolve_type_id_from(db.db(), decl_file, "decl", "Malformed").expect("Malformed");
    let mal_loc = type_alias_in_scope(
        db.db(),
        decl_file,
        &class_and_enclosing(db.db(), mal_id),
        &named(&[], "MissingOuter", vec![]),
    )
    .expect("MissingOuter");
    let mal_decl = expanded_alias_decl(db.db(), decl_file, mal_loc).expect("mal_decl");
    assert_eq!(mal_decl.body.error_kind(), Some(AliasError::Unresolved));
}

/// An alias chain whose naive tree expansion has 2^30 leaves expands in
/// bounded unique DAG nodes and bounded time, DAG-safe equality/hashing stays
/// linear, and asymmetric or over-deep expansions stop deterministically with
/// `AliasError::LimitExceeded`.
#[test]
fn exponential_alias_chain_expands_in_bounded_nodes_and_time() {
    use std::collections::hash_map::DefaultHasher;
    use std::fmt::Write;
    use std::hash::{Hash, Hasher};
    use std::time::Instant;

    let mut src = String::from("package exp\nclass Pair<A, B>\n");
    // 1. Symmetric doubling chain: A30 has 2^30 Int leaves in a naive tree.
    src.push_str("typealias A0 = Int\n");
    for i in 1..=30 {
        let _ = writeln!(src, "typealias A{i} = Pair<A{}, A{}>", i - 1, i - 1);
    }
    // 2. Generic doubling chain: D8 exceeds MAX_ALIAS_EXPANSION_DEPTH (64).
    src.push_str("typealias D1<T> = Pair<T, T>\n");
    for i in 2..=30 {
        let _ = writeln!(src, "typealias D{i}<T> = D{}<D{}<T>>", i - 1, i - 1);
    }
    // 3. Asymmetric exponential chain: distinct argument permutations per branch.
    src.push_str("typealias B1<T, U> = Pair<T, U>\n");
    for i in 2..=20 {
        let _ = writeln!(
            src,
            "typealias B{i}<T, U> = B{}<B{}<T, U>, B{}<U, T>>",
            i - 1,
            i - 1,
            i - 1
        );
    }
    // 4. Linear chain exceeding MAX_ALIAS_EXPANSION_DEPTH (64).
    src.push_str("typealias C0 = Int\n");
    for i in 1..=70 {
        let _ = writeln!(src, "typealias C{i} = C{}", i - 1);
    }

    let start = Instant::now();
    let mut db = TestDb::new();
    let (_, file) = db.add_file_at("exp/Exp.kt", &src, Language::Kotlin);
    db.seal_workspace();

    // A30 expands cleanly via DAG sharing: 30 Pair nodes + 1 Int leaf = 31 unique nodes.
    let a30_loc = type_alias_named(db.db(), file, &named(&[], "A30", vec![])).expect("A30");
    let a30 = expanded_alias_decl(db.db(), file, a30_loc).expect("A30 expanded");
    assert!(
        matches!(a30.body.as_ref(), ExpandedAliasType::Class { .. }),
        "A30 should expand via DAG sharing, got {:?}",
        a30.body
    );
    assert_eq!(a30.body.unique_node_count(), 31);
    assert_eq!(a30.body.max_depth(), 30);

    // DAG-memoized equality and hashing match across two distinct databases
    // (different Arc addresses) in bounded time.
    let mut db2 = TestDb::new();
    let (_, file2) = db2.add_file_at("exp/Exp.kt", &src, Language::Kotlin);
    db2.seal_workspace();
    let a30_loc2 = type_alias_named(db2.db(), file2, &named(&[], "A30", vec![])).expect("A30 #2");
    let a30_2 = expanded_alias_decl(db2.db(), file2, a30_loc2).expect("A30 #2 expanded");
    let hash_of = |ty: &ExpandedAliasType<'_>| {
        let mut h = DefaultHasher::new();
        ty.hash(&mut h);
        h.finish()
    };
    assert_eq!(a30.body.unique_node_count(), a30_2.body.unique_node_count());
    // Comparing against a freshly cloned copy inside the same db verifies
    // structural equality without relying on Arc::ptr_eq.
    let cloned_body = (*a30.body).clone();
    assert_eq!(*a30.body, cloned_body);
    assert_eq!(hash_of(&a30.body), hash_of(&cloned_body));

    // Tree projection of the 2^30-path DAG stops cleanly at MAX_TYPE_REF_NODES.
    assert_eq!(a30.body.to_type_ref(db.db()), TypeRef::Error);

    // Generic doubling chain, asymmetric exponential chain, and >64 linear
    // chain all terminate cleanly with AliasError::LimitExceeded.
    for oversized in ["D30", "B20", "C65", "C70"] {
        let loc = type_alias_named(db.db(), file, &named(&[], oversized, vec![]))
            .unwrap_or_else(|| panic!("{oversized} loc"));
        let decl = expanded_alias_decl(db.db(), file, loc).expect("oversized decl");
        assert_eq!(
            decl.body.error_kind(),
            Some(AliasError::LimitExceeded),
            "{oversized} must yield LimitExceeded"
        );
        assert_eq!(decl.body.to_type_ref(db.db()), TypeRef::Error);
    }

    // C64 sits right at MAX_ALIAS_EXPANSION_DEPTH and still resolves cleanly.
    let c64_loc = type_alias_named(db.db(), file, &named(&[], "C64", vec![])).expect("C64");
    let c64 = expanded_alias_decl(db.db(), file, c64_loc).expect("C64 expanded");
    assert_eq!(fqn_string(&c64.body.to_type_ref(db.db())), "kotlin.Int");

    assert!(
        start.elapsed().as_secs() < 10,
        "bounded expansion regressed in wall time: {:?}",
        start.elapsed()
    );
}

/// Recursive aliases — direct, mutual, in a type argument, through an import,
/// through a nested alias, and through a supertype — all terminate and follow
/// the recovery contract (`AliasError::Recursive`, projecting to `TypeRef::Error`).
#[test]
fn recursive_aliases_terminate_with_recursive_error() {
    let mut db = TestDb::new();
    let (_, file_a) = db.add_file_at(
        "cycle_a/A.kt",
        "package cycle_a\nimport cycle_b.CycleB\ntypealias CycleA = CycleB\n",
        Language::Kotlin,
    );
    db.add_file_at(
        "cycle_b/B.kt",
        "package cycle_b\nimport cycle_a.CycleA\ntypealias CycleB = CycleA\n",
        Language::Kotlin,
    );
    let (_, file_main) = db.add_file_at(
        "p/Cycles.kt",
        r#"package p

typealias Direct = Direct
typealias MutualA = MutualB
typealias MutualB = MutualA
typealias InArg = List<InArg>

class Host {
    typealias Own = Own
    typealias Qualified = Host.Qualified
    typealias NestedA = NestedB
    typealias NestedB = NestedA
}
typealias Outside = MutualA

class SuperCycle : SuperCycleAlias()
typealias SuperCycleAlias = SuperCycle.Inherited

class MemberSuperCycle : MemberSuperCycle.SuperAlias() {
    typealias SuperAlias = InheritedFromSuper
}
"#,
        Language::Kotlin,
    );
    db.seal_workspace();

    // An alias that only names one on a cycle isn't on the cycle, also when
    // its expansion is the first to reach the cycle.
    let on_cycle = |alias_name: &str| {
        let loc = type_alias_named(db.db(), file_main, &named(&[], alias_name, vec![]))
            .unwrap_or_else(|| panic!("{alias_name}"));
        alias_on_cycle(db.db(), loc)
    };
    assert!(!on_cycle("Outside"));
    for alias_name in ["Direct", "MutualA", "MutualB", "InArg"] {
        assert!(on_cycle(alias_name), "{alias_name}");
    }

    // Direct, mutual, and in-argument recursive aliases all sit on a cycle
    // and therefore stand for no type (`AliasError::Recursive`).
    for alias_name in ["Direct", "MutualA", "MutualB", "InArg"] {
        let loc = type_alias_named(db.db(), file_main, &named(&[], alias_name, vec![]))
            .unwrap_or_else(|| panic!("{alias_name}"));
        let decl = expanded_alias_decl(db.db(), file_main, loc).expect(alias_name);
        assert_eq!(
            decl.body.error_kind(),
            Some(AliasError::Recursive),
            "{alias_name}"
        );
        assert_eq!(decl.body.to_type_ref(db.db()), TypeRef::Error);
    }

    // Cross-file import cycle.
    let imp_loc = type_alias_named(db.db(), file_a, &named(&[], "CycleA", vec![])).expect("CycleA");
    let imp_decl = expanded_alias_decl(db.db(), file_a, imp_loc).expect("CycleA decl");
    assert_eq!(imp_decl.body.error_kind(), Some(AliasError::Recursive));

    // Nested/member recursive aliases.
    let host_id = resolve_type_id_from(db.db(), file_main, "p", "Host").expect("Host");
    let host_enc = class_and_enclosing(db.db(), host_id);
    for member in ["Own", "Qualified", "NestedA", "NestedB"] {
        let loc = type_alias_in_scope(db.db(), file_main, &host_enc, &named(&[], member, vec![]))
            .unwrap_or_else(|| panic!("Host.{member}"));
        let decl = expanded_alias_decl(db.db(), file_main, loc).expect(member);
        assert_eq!(
            decl.body.error_kind(),
            Some(AliasError::Recursive),
            "Host.{member}"
        );
        assert_eq!(decl.body.to_type_ref(db.db()), TypeRef::Error);
    }

    // Genuine supertype-hierarchy alias cycles: expanding `SuperCycleAlias`
    // walks `SuperCycle`'s hierarchy (`source_supertypes`), which resolves
    // `SuperCycle`'s superclass clause back to `SuperCycleAlias`.
    let super_cycle_loc =
        type_alias_named(db.db(), file_main, &named(&[], "SuperCycleAlias", vec![]))
            .expect("SuperCycleAlias");
    let super_cycle_decl =
        expanded_alias_decl(db.db(), file_main, super_cycle_loc).expect("SuperCycleAlias decl");
    assert_eq!(
        super_cycle_decl.body.error_kind(),
        Some(AliasError::Recursive)
    );
    assert_eq!(super_cycle_decl.body.to_type_ref(db.db()), TypeRef::Error);

    let member_super = resolve_type_id_from(db.db(), file_main, "p", "MemberSuperCycle")
        .expect("MemberSuperCycle");
    let member_super_loc = type_alias_in_scope(
        db.db(),
        file_main,
        &class_and_enclosing(db.db(), member_super),
        &named(&[], "SuperAlias", vec![]),
    )
    .expect("MemberSuperCycle.SuperAlias");
    let member_super_decl =
        expanded_alias_decl(db.db(), file_main, member_super_loc).expect("SuperAlias decl");
    assert_eq!(
        member_super_decl.body.error_kind(),
        Some(AliasError::Recursive)
    );
    assert_eq!(member_super_decl.body.to_type_ref(db.db()), TypeRef::Error);
}
