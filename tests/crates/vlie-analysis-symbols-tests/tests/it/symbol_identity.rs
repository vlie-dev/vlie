// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_analysis_symbols::symbol`.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_analysis_symbols::navigation::{file_bodies, view_of};
use vlie_analysis_symbols::symbol::{
    PropertyAccessor, class_stub, declared_symbol, member_symbol, owner_of, property_accessors,
    property_of,
};
use vlie_binary_archives::JarReader;
use vlie_binary_declarations::kotlin_model::{
    JvmMemberSignature, JvmPropertySignature, KotlinFunction, KotlinMemberInfo, KotlinMemberKind,
    KotlinModality, KotlinModifiers, KotlinProperty, KotlinPropertyRole, KotlinType,
    KotlinVisibility,
};
use vlie_binary_declarations::{ClassStub, MemberKind, MemberStub};
use vlie_declaration_index::{
    ClassViewKey, SourceView, TypeAliasLoc, classpath_type_id, declared_nested_type_id,
    resolve_type_id, source_facade, type_decl_in,
};
use vlie_declaration_types::{MemberDecl, MemberDeclKind, ParamDecl};
use vlie_hir_queries::{DefKind, MemberId, function_body};
use vlie_item_tree::{Modifiers, Name, Visibility};
use vlie_salsa::{Db, DeclOrigin, FqName, SourceFile, TestDb, TypeId};

use crate::support::{
    attach_memory_fixture_jars, db_with_fixture_jars, fixture_jar_bytes, single_java_sealed,
    single_kotlin_sealed,
};

fn is_prop(k: &MemberDeclKind) -> bool {
    matches!(k, MemberDeclKind::Property { .. })
}
fn is_method(k: &MemberDeclKind) -> bool {
    matches!(k, MemberDeclKind::Method { .. })
}
fn is_field(k: &MemberDeclKind) -> bool {
    matches!(k, MemberDeclKind::Field { .. })
}

fn make_member_decl(name: &str, kind: MemberDeclKind, member_index: u32) -> MemberDecl {
    MemberDecl {
        name: Name::new(name),
        kind,
        visibility: Visibility::Public,
        modifiers: Modifiers::EMPTY,
        annotations: Box::new([]),
        member_index,
        source_location: None,
        setter_visibility: None,
    }
}

fn jvm_sig(name: &str, desc: &str) -> JvmMemberSignature {
    JvmMemberSignature {
        name: SmolStr::new(name),
        desc: SmolStr::new(desc),
    }
}

fn fn_stub(name: &str) -> MemberStub {
    let func = KotlinFunction {
        name: SmolStr::new(name),
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        member_kind: KotlinMemberKind::Declaration,
        modifiers: KotlinModifiers::default(),
        type_parameters: Vec::new(),
        receiver: None,
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        value_parameters: Vec::new(),
        return_type: KotlinType::class("kotlin.Unit"),
        contract: None,
        jvm_signature: None,
        annotations: Vec::new(),
        hidden_api_since: None,
    };
    MemberStub {
        name: SmolStr::new(name),
        kotlin_info: Some(KotlinMemberInfo::Function(Box::new(func))),
        ..MemberStub::default()
    }
}

fn prop_stub(
    name: &str,
    is_var: bool,
    jvm: JvmPropertySignature,
    linked: (Option<&str>, Option<&str>, Option<&str>),
) -> MemberStub {
    let prop = KotlinProperty {
        name: SmolStr::new(name),
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        member_kind: KotlinMemberKind::Declaration,
        modifiers: KotlinModifiers::default().with(KotlinModifiers::VAR, is_var),
        type_parameters: Vec::new(),
        receiver: None,
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        return_type: KotlinType::class("kotlin.Int"),
        getter: None,
        getter_contract: None,
        setter: None,
        setter_parameter: None,
        jvm,
        annotations: Vec::new(),
        hidden_api_since: None,
    };
    MemberStub {
        name: SmolStr::new(name),
        kind: MemberKind::Property {
            is_static: false,
            is_var,
            is_const: false,
            is_lateinit: false,
            getter: linked.0.map(SmolStr::new),
            setter: linked.1.map(SmolStr::new),
            backing_field: linked.2.map(SmolStr::new),
        },
        kotlin_info: Some(KotlinMemberInfo::Property(Box::new(prop))),
        ..MemberStub::default()
    }
}

fn getter_prop_stub(name: &str, sig: Option<(&str, &str)>, linked: Option<&str>) -> MemberStub {
    let jvm = JvmPropertySignature {
        getter: sig.map(|(n, d)| jvm_sig(n, d)),
        ..JvmPropertySignature::default()
    };
    prop_stub(name, false, jvm, (linked, None, None))
}

fn part_stub(
    jvm_name: &str,
    desc: &str,
    is_field: bool,
    property: &str,
    role: KotlinPropertyRole,
) -> MemberStub {
    let kind = if is_field {
        MemberKind::Field {
            is_static: false,
            is_volatile: false,
        }
    } else {
        MemberKind::Method {
            is_static: false,
            is_default: false,
            is_vararg: false,
        }
    };
    MemberStub {
        name: SmolStr::new(jvm_name),
        kind,
        jvm_descriptor: SmolStr::new(desc),
        kotlin_info: Some(KotlinMemberInfo::PropertyPart {
            property: SmolStr::new(property),
            role,
        }),
        ..MemberStub::default()
    }
}

fn db_with_jar(jar_name: &str) -> (TestDb, SourceFile) {
    let (mut db, sf) = TestDb::single_java("package p; class Reader {}");
    attach_memory_fixture_jars(&mut db, &[jar_name]);
    db.seal_workspace();
    (db, sf)
}

fn view_sym<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
    pred: fn(&MemberDeclKind) -> bool,
) -> DefKind<'db> {
    let found = type_decl_in(db, view, owner)
        .members_by_name(db, &Name::new(name))
        .iter()
        .find(|m| pred(&m.kind))
        .cloned()
        .unwrap_or_else(|| panic!("member {name:?} not found in view"));
    member_symbol(owner, &found)
}

#[test]
fn property_of_resolves_relocated_property_accessors_and_field() {
    let (db, java_file) = db_with_jar("relocated-annotations.jar");
    let db = db.db();

    let stub = class_stub(db, 0, &SmolStr::new("shaded/ann/AnnotatedHolder.class"))
        .expect("AnnotatedHolder stub");
    assert_eq!(stub.fqn.as_str(), "shaded.ann.AnnotatedHolder");

    let (prop_idx, prop_member) = stub
        .members
        .iter()
        .enumerate()
        .find(|(_, m)| m.name == "prop" && matches!(m.kind, MemberKind::Property { .. }))
        .expect("relocated property `prop`");

    let accessors = property_accessors(prop_member).expect("property accessors");
    assert_eq!(accessors[0].role, KotlinPropertyRole::Getter);
    assert_eq!(accessors[1].role, KotlinPropertyRole::BackingField);
    assert_eq!(accessors[2].role, KotlinPropertyRole::Setter);
    assert_eq!(
        accessors[0].signature.map(|s| s.desc.as_str()),
        Some("()Lshaded/ann/Foo;")
    );
    assert_eq!(
        accessors[2].signature.map(|s| s.desc.as_str()),
        Some("(Lshaded/ann/Foo;)V")
    );

    let holder_tid =
        classpath_type_id(db, "shaded.ann", "AnnotatedHolder").expect("AnnotatedHolder tid");
    let expected = DefKind::Property(MemberId::new(holder_tid, prop_idx as u32));
    let jvm_view = view_of(db, java_file);
    let mut seen_roles = Vec::new();

    for (idx, part) in stub.members.iter().enumerate() {
        let Some(KotlinMemberInfo::PropertyPart { property, role }) = &part.kotlin_info else {
            continue;
        };
        if property != "prop"
            || !matches!(
                role,
                KotlinPropertyRole::Getter
                    | KotlinPropertyRole::Setter
                    | KotlinPropertyRole::BackingField
            )
        {
            continue;
        }
        let resolved = property_of(&stub, part)
            .unwrap_or_else(|| panic!("property_of failed for {role:?} {}", part.name));
        assert!(std::ptr::eq(resolved, prop_member));
        seen_roles.push(*role);

        let part_sym = if matches!(part.kind, MemberKind::Field { .. }) {
            DefKind::Field(MemberId::new(holder_tid, idx as u32))
        } else {
            DefKind::Function(MemberId::new(holder_tid, idx as u32))
        };
        assert!(declared_symbol(db, ClassViewKey::POOL, &part_sym) == expected);
        assert!(declared_symbol(db, jvm_view, &part_sym) == expected);
    }

    assert!(seen_roles.contains(&KotlinPropertyRole::Getter));
    assert!(seen_roles.contains(&KotlinPropertyRole::Setter));
    assert!(seen_roles.contains(&KotlinPropertyRole::BackingField));
}

#[test]
fn owner_of_and_declared_symbol_cover_all_def_kind_variants() {
    let mut db = TestDb::new();
    let (kt_file, _) = db.add_kotlin("package p\nclass C {\n    fun f(x: Int) { val y = x }\n}\n");
    let (java_file, _) = db.add_java("package p; class J {}\n");
    db.seal_workspace();
    let db = db.db();

    let tid = resolve_type_id(db, "p", "C").expect("C");
    let member = MemberId::new(tid, 0);
    for owned in [
        DefKind::Type(tid),
        DefKind::Function(member),
        DefKind::Field(member),
        DefKind::Property(member),
        DefKind::Constructor(member),
    ] {
        assert_eq!(owner_of(&owned), Some(tid));
    }

    let func = file_bodies(db, kt_file)
        .into_iter()
        .find(|&f| !function_body(db, f).body.bindings.is_empty())
        .expect("body with local binding");
    let (binding, _) = function_body(db, func)
        .body
        .bindings
        .iter()
        .next()
        .expect("binding");
    let jvm_view = view_of(db, java_file);

    let non_owned = [
        DefKind::Local {
            body_owner: func,
            binding,
        },
        DefKind::TypeParam {
            owner: tid,
            index: 0,
        },
        DefKind::Package(vlie_salsa::Name::new(db, SmolStr::new("p"))),
        DefKind::TypeAlias(TypeAliasLoc::Source {
            file: kt_file.file_id(db),
            item_index: 0,
        }),
        DefKind::TypeAlias(TypeAliasLoc::Member {
            owner: tid,
            index: 0,
        }),
        DefKind::TypeAlias(TypeAliasLoc::Library {
            facade: tid,
            index: 0,
        }),
    ];
    for sym in non_owned {
        assert_eq!(owner_of(&sym), None);
        assert!(declared_symbol(db, ClassViewKey::POOL, &sym) == sym);
        assert!(declared_symbol(db, jvm_view, &sym) == sym);
    }
    assert!(declared_symbol(db, ClassViewKey::POOL, &DefKind::Type(tid)) == DefKind::Type(tid));
    assert!(declared_symbol(db, jvm_view, &DefKind::Type(tid)) == DefKind::Type(tid));
}

#[test]
fn member_symbol_maps_every_member_decl_kind() {
    let (db, _file) = single_kotlin_sealed("package p\nclass Host\n");
    let db = db.db();
    let owner = resolve_type_id(db, "p", "Host").expect("Host");

    let cases = [
        (
            make_member_decl(
                "m",
                MemberDeclKind::Method {
                    params: Box::new([ParamDecl {
                        name: Name::new("a"),
                        has_default: false,
                        is_vararg: false,
                    }]),
                    receiver_type_index: None,
                    is_default: false,
                },
                10,
            ),
            DefKind::Function(MemberId::new(owner, 10)),
        ),
        (
            make_member_decl(
                "<init>",
                MemberDeclKind::Constructor {
                    params: Box::new([]),
                },
                11,
            ),
            DefKind::Constructor(MemberId::new(owner, 11)),
        ),
        (
            make_member_decl(
                "p",
                MemberDeclKind::Property {
                    is_var: true,
                    has_custom_getter: false,
                    has_custom_setter: false,
                    has_delegate: false,
                    receiver_type_index: None,
                },
                12,
            ),
            DefKind::Property(MemberId::new(owner, 12)),
        ),
        (
            make_member_decl("f", MemberDeclKind::Field { is_const: false }, 13),
            DefKind::Field(MemberId::new(owner, 13)),
        ),
        (
            make_member_decl("C", MemberDeclKind::Field { is_const: true }, 14),
            DefKind::Field(MemberId::new(owner, 14)),
        ),
        (
            make_member_decl("RED", MemberDeclKind::EnumConstant, 15),
            DefKind::Field(MemberId::new(owner, 15)),
        ),
    ];
    for (decl, expected) in cases {
        let actual = member_symbol(owner, &decl);
        assert!(actual == expected);
        assert_eq!(owner_of(&actual), Some(owner));
    }
}

#[test]
fn declared_symbol_java_reading_kotlin_properties_and_boolean_is_prefix() {
    let kt_src = "package p\nclass Box {\n    var count: Int = 1\n    var isReady: Boolean = false\n    val label: String = \"ok\"\n}\n";
    let mut db = TestDb::new();
    let (kt_file, _) = db.add_kotlin(kt_src);
    let (java_file, _) = db.add_java("package p; class Reader {}");
    db.seal_workspace();
    let db = db.db();

    let box_tid = resolve_type_id(db, "p", "Box").expect("Box");
    let jvm = view_of(db, java_file);
    let kt = view_of(db, kt_file);
    assert_eq!(jvm.source_view(), SourceView::Jvm);
    assert_eq!(kt.source_view(), SourceView::Declared);

    let count = view_sym(db, kt, box_tid, "count", is_prop);
    let ready = view_sym(db, kt, box_tid, "isReady", is_prop);
    let label = view_sym(db, kt, box_tid, "label", is_prop);

    for (jvm_sym, expected) in [
        (view_sym(db, jvm, box_tid, "getCount", is_method), count),
        (view_sym(db, jvm, box_tid, "setCount", is_method), count),
        (view_sym(db, jvm, box_tid, "count", is_field), count),
        (view_sym(db, jvm, box_tid, "isReady", is_method), ready),
        (view_sym(db, jvm, box_tid, "setReady", is_method), ready),
        (view_sym(db, jvm, box_tid, "isReady", is_field), ready),
        (view_sym(db, jvm, box_tid, "getLabel", is_method), label),
        (view_sym(db, jvm, box_tid, "label", is_field), label),
    ] {
        assert!(declared_symbol(db, jvm, &jvm_sym) == expected);
    }
    assert!(declared_symbol(db, kt, &count) == count);
}

#[test]
fn declared_symbol_java_reading_jvm_annotations_object_and_facade() {
    let kt_src = r#"
@file:JvmName("Helpers")
package p
fun topRun(): Int = 1
var topCount: Int = 2
object Singleton { fun ping(): Int = 3 }
class Service {
    @JvmName("computeCustom") fun compute(): Int = 1
    @get:JvmName("readTitle") @set:JvmName("writeTitle") var title: String = "a"
    @JvmOverloads fun greet(a: Int = 1, b: String = "x"): Int = a
    companion object {
        @JvmStatic fun create(): Int = 7
        @JvmStatic var shared: Int = 0
    }
}
"#;
    let mut db = TestDb::new();
    let (kt_file, _) = db.add_kotlin(kt_src);
    let (java_file, _) = db.add_java("package p; class Caller {}");
    db.seal_workspace();
    let db = db.db();

    let jvm = view_of(db, java_file);
    let kt = view_of(db, kt_file);
    let svc = resolve_type_id(db, "p", "Service").expect("Service");
    let comp = declared_nested_type_id(db, svc, "Companion").expect("Companion");
    let single = resolve_type_id(db, "p", "Singleton").expect("Singleton");
    let facade = source_facade(db, kt_file).expect("Helpers facade");

    let title = view_sym(db, kt, svc, "title", is_prop);
    let shared = view_sym(db, kt, comp, "shared", is_prop);
    let top_count = view_sym(db, kt, facade, "topCount", is_prop);

    for (jvm_sym, expected) in [
        (
            view_sym(db, jvm, svc, "computeCustom", is_method),
            view_sym(db, kt, svc, "compute", is_method),
        ),
        (view_sym(db, jvm, svc, "readTitle", is_method), title),
        (view_sym(db, jvm, svc, "writeTitle", is_method), title),
        (
            view_sym(db, jvm, svc, "create", is_method),
            view_sym(db, kt, comp, "create", is_method),
        ),
        (view_sym(db, jvm, svc, "getShared", is_method), shared),
        (view_sym(db, jvm, svc, "setShared", is_method), shared),
        (
            view_sym(db, jvm, svc, "Companion", is_field),
            DefKind::Type(comp),
        ),
        (
            view_sym(db, jvm, single, "INSTANCE", is_field),
            DefKind::Type(single),
        ),
        (
            view_sym(db, jvm, facade, "topRun", is_method),
            view_sym(db, kt, facade, "topRun", is_method),
        ),
        (
            view_sym(db, jvm, facade, "getTopCount", is_method),
            top_count,
        ),
        (
            view_sym(db, jvm, facade, "setTopCount", is_method),
            top_count,
        ),
        (view_sym(db, jvm, facade, "topCount", is_field), top_count),
    ] {
        assert!(declared_symbol(db, jvm, &jvm_sym) == expected);
    }

    let greet_decl = view_sym(db, kt, svc, "greet", is_method);
    let overloads: Vec<MemberDecl> = type_decl_in(db, jvm, svc)
        .members_by_name(db, &Name::new("greet"))
        .iter()
        .cloned()
        .collect();
    assert_eq!(overloads.len(), 3);
    for overload in &overloads {
        assert!(declared_symbol(db, jvm, &member_symbol(svc, overload)) == greet_decl);
    }
}

#[test]
fn declared_symbol_same_language_passthrough_and_invalid_index_fallback() {
    let (jdb, jfile) =
        single_java_sealed("package p; public class J { int x; int getX() { return x; } }");
    let db = jdb.db();
    let j_tid = resolve_type_id(db, "p", "J").expect("J");
    let jvm = view_of(db, jfile);
    let get_x = view_sym(db, jvm, j_tid, "getX", is_method);
    let field_x = view_sym(db, jvm, j_tid, "x", is_field);
    assert!(declared_symbol(db, jvm, &get_x) == get_x);
    assert!(declared_symbol(db, jvm, &field_x) == field_x);

    let mut mixed = TestDb::new();
    let (_kt, _) = mixed.add_kotlin("package p\nclass K { val a: Int = 1 }\n");
    let (java_reader, _) = mixed.add_java("package p; class R {}");
    mixed.seal_workspace();
    let mdb = mixed.db();
    let bogus = DefKind::Function(MemberId::new(
        resolve_type_id(mdb, "p", "K").expect("K"),
        9999,
    ));
    assert!(declared_symbol(mdb, view_of(mdb, java_reader), &bogus) == bogus);
}

#[test]
fn declared_symbol_bytecode_property_parts_across_fixture_jars() {
    let (db, java_file) = db_with_fixture_jars("package p; class Use {}", false);
    let db = db.db();
    let jvm = view_of(db, java_file);

    let dp_tid = classpath_type_id(db, "com.example", "DataPoint").expect("DataPoint");
    let dp_stub = class_stub(db, 0, &SmolStr::new("com/example/DataPoint.class")).expect("stub");
    let pos = |p: fn(&MemberStub) -> bool| dp_stub.members.iter().position(p).expect("m") as u32;
    let expected_x = DefKind::Property(MemberId::new(
        dp_tid,
        pos(|m| m.name == "x" && matches!(m.kind, MemberKind::Property { .. })),
    ));
    let get_x = DefKind::Function(MemberId::new(dp_tid, pos(|m| m.name == "getX")));
    let field_x = DefKind::Field(MemberId::new(
        dp_tid,
        pos(|m| m.name == "x" && matches!(m.kind, MemberKind::Field { .. })),
    ));
    let copy_sym = DefKind::Function(MemberId::new(
        dp_tid,
        pos(|m| m.name == "copy" && matches!(m.kind, MemberKind::Method { .. })),
    ));
    for view in [ClassViewKey::POOL, jvm] {
        assert!(declared_symbol(db, view, &get_x) == expected_x);
        assert!(declared_symbol(db, view, &field_x) == expected_x);
        assert!(declared_symbol(db, view, &copy_sym) == copy_sym);
        assert!(declared_symbol(db, view, &expected_x) == expected_x);
    }

    let animal_tid = classpath_type_id(db, "com.example", "Animal").expect("Animal");
    let animal_stub = class_stub(db, 1, &SmolStr::new("com/example/Animal.class")).expect("stub");
    let get_name_idx = animal_stub
        .members
        .iter()
        .position(|m| m.name == "getName")
        .expect("Animal.getName") as u32;
    let get_name = DefKind::Function(MemberId::new(animal_tid, get_name_idx));
    assert!(declared_symbol(db, jvm, &get_name) == get_name);

    // kotlin-legacy-1.3.jar (jar index 2): every PropertyPart resolves consistently.
    let mut reader = JarReader::from_reader(std::io::Cursor::new(fixture_jar_bytes(
        "kotlin-legacy-1.3.jar",
    )))
    .expect("legacy jar");
    let entries = reader.class_entries(None).expect("legacy entries");
    assert!(!entries.is_empty());
    let mut stubs_checked = 0usize;
    for (fqn, entry_path) in entries {
        let Some(stub) = class_stub(db, 2, &SmolStr::new(&entry_path)) else {
            continue;
        };
        stubs_checked += 1;
        let (pkg, simple) = fqn.rsplit_once('.').unwrap_or(("", fqn.as_str()));
        let segments: Vec<&str> = simple.split('$').collect();
        let tid = TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::from_segments(pkg, &segments),
        );
        for (idx, member) in stub.members.iter().enumerate() {
            let Some(prop_member) = property_of(&stub, member) else {
                continue;
            };
            let prop_idx = stub
                .members
                .iter()
                .position(|c| std::ptr::eq(c, prop_member))
                .expect("idx") as u32;
            let part_sym = if matches!(member.kind, MemberKind::Field { .. }) {
                DefKind::Field(MemberId::new(tid, idx as u32))
            } else {
                DefKind::Function(MemberId::new(tid, idx as u32))
            };
            assert!(
                declared_symbol(db, ClassViewKey::POOL, &part_sym)
                    == DefKind::Property(MemberId::new(tid, prop_idx))
            );
        }
    }
    assert!(stubs_checked > 0);
}

#[test]
fn class_stub_valid_missing_out_of_bounds_and_no_classpath() {
    let empty_db = TestDb::new();
    assert!(
        class_stub(
            empty_db.db(),
            0,
            &SmolStr::new("com/example/DataPoint.class")
        )
        .is_none()
    );

    let (db, _sf) = db_with_fixture_jars("package p; class U {}", false);
    let db = db.db();

    let dp_a = class_stub(db, 0, &SmolStr::new("com/example/DataPoint.class")).expect("DataPoint");
    let dp_b = class_stub(db, 0, &SmolStr::new("com/example/DataPoint.class")).expect("DataPoint");
    assert_eq!(dp_a.fqn.as_str(), "com.example.DataPoint");
    assert!(Arc::ptr_eq(&dp_a, &dp_b));

    let animal = class_stub(db, 1, &SmolStr::new("com/example/Animal.class")).expect("Animal");
    assert_eq!(animal.fqn.as_str(), "com.example.Animal");

    assert!(class_stub(db, 0, &SmolStr::new("com/example/DoesNotExist.class")).is_none());
    for bad_jar in [4u32, 99, u32::MAX] {
        assert!(class_stub(db, bad_jar, &SmolStr::new("com/example/DataPoint.class")).is_none());
    }
}

#[test]
fn property_accessors_extracts_roles_and_rejects_non_properties() {
    let g_sig = jvm_sig("getVal", "()I");
    let f_sig = jvm_sig("valField", "I");
    let s_sig = jvm_sig("setVal", "(I)V");
    let prop = prop_stub(
        "value",
        true,
        JvmPropertySignature {
            getter: Some(g_sig.clone()),
            field: Some(f_sig.clone()),
            setter: Some(s_sig.clone()),
            ..JvmPropertySignature::default()
        },
        (Some("getVal"), Some("setVal"), Some("valField")),
    );

    let [g, f, s]: [PropertyAccessor<'_>; 3] =
        property_accessors(&prop).expect("property accessors");
    assert_eq!(
        (g.role, g.signature, g.linked),
        (KotlinPropertyRole::Getter, Some(&g_sig), Some("getVal"))
    );
    assert_eq!(
        (f.role, f.signature, f.linked),
        (
            KotlinPropertyRole::BackingField,
            Some(&f_sig),
            Some("valField")
        )
    );
    assert_eq!(
        (s.role, s.signature, s.linked),
        (KotlinPropertyRole::Setter, Some(&s_sig), Some("setVal"))
    );

    assert!(property_accessors(&MemberStub::default()).is_none());
    assert!(property_accessors(&fn_stub("f")).is_none());
    assert!(
        property_accessors(&part_stub(
            "getVal",
            "()I",
            false,
            "value",
            KotlinPropertyRole::Getter
        ))
        .is_none()
    );
    let mismatched_kind = MemberStub {
        name: SmolStr::new("value"),
        kind: MemberKind::Field {
            is_static: false,
            is_volatile: false,
        },
        kotlin_info: prop.kotlin_info.clone(),
        ..MemberStub::default()
    };
    assert!(property_accessors(&mismatched_kind).is_none());
}

#[test]
fn property_of_synthetic_signature_linked_fallback_and_edge_rejections() {
    use KotlinPropertyRole as Role;
    let mut stub = ClassStub::new(SmolStr::new("p.Synth"));
    stub.members = vec![
        prop_stub(
            "sigProp",
            true,
            JvmPropertySignature {
                getter: Some(jvm_sig("getSigProp", "()I")),
                field: Some(jvm_sig("sigProp", "I")),
                setter: Some(jvm_sig("setSigProp", "(I)V")),
                ..JvmPropertySignature::default()
            },
            (None, None, None),
        ),
        prop_stub(
            "linkProp",
            true,
            JvmPropertySignature::default(),
            (Some("getLinkProp"), Some("setLinkProp"), Some("linkProp")),
        ),
        getter_prop_stub("dup", Some(("getDup", "()I")), Some("getDup")),
        getter_prop_stub(
            "dup",
            Some(("getDup", "(Ljava/lang/String;)I")),
            Some("getDup"),
        ),
        getter_prop_stub("ambigSig", Some(("getAmbigSig", "()I")), None),
        getter_prop_stub("ambigSig", Some(("getAmbigSig", "()I")), None),
        getter_prop_stub("ambigLink", None, Some("getAmbigLink")),
        getter_prop_stub("ambigLink", None, Some("getAmbigLink")),
        getter_prop_stub(
            "strictSig",
            Some(("getStrictSig", "()Ljava/lang/String;")),
            Some("getStrictSig"),
        ),
        MemberStub {
            kind: MemberKind::Field {
                is_static: false,
                is_volatile: false,
            },
            ..fn_stub("notProp")
        },
        MemberStub {
            name: SmolStr::new("f$default"),
            kotlin_info: Some(KotlinMemberInfo::DefaultBridge {
                of: SmolStr::new("f"),
            }),
            ..MemberStub::default()
        },
    ];

    for (part, expected_idx) in [
        (
            part_stub("getSigProp", "()I", false, "sigProp", Role::Getter),
            0usize,
        ),
        (
            part_stub("setSigProp", "(I)V", false, "sigProp", Role::Setter),
            0,
        ),
        (
            part_stub("sigProp", "I", true, "sigProp", Role::BackingField),
            0,
        ),
        (
            part_stub("getLinkProp", "()I", false, "linkProp", Role::Getter),
            1,
        ),
        (
            part_stub("setLinkProp", "(I)V", false, "linkProp", Role::Setter),
            1,
        ),
        (
            part_stub("linkProp", "I", true, "linkProp", Role::BackingField),
            1,
        ),
        (part_stub("getDup", "()I", false, "dup", Role::Getter), 2),
        (
            part_stub(
                "getDup",
                "(Ljava/lang/String;)I",
                false,
                "dup",
                Role::Getter,
            ),
            3,
        ),
    ] {
        let found = property_of(&stub, &part).expect("expected unique property");
        assert!(std::ptr::eq(found, &stub.members[expected_idx]));
    }

    for rejected in [
        part_stub("getAmbigSig", "()I", false, "ambigSig", Role::Getter),
        part_stub("getAmbigLink", "()I", false, "ambigLink", Role::Getter),
        part_stub("getStrictSig", "()I", false, "strictSig", Role::Getter),
        part_stub(
            "getOther",
            "()Ljava/lang/String;",
            false,
            "strictSig",
            Role::Getter,
        ),
        part_stub(
            "getStrictSig",
            "()Ljava/lang/String;",
            false,
            "strictSig",
            Role::Setter,
        ),
        part_stub(
            "getStrictSig$annotations",
            "()V",
            false,
            "strictSig",
            Role::SyntheticAnnotations,
        ),
        part_stub(
            "getStrictSig$delegate",
            "()Ljava/lang/Object;",
            false,
            "strictSig",
            Role::Delegate,
        ),
        part_stub("getNotProp", "()I", false, "notProp", Role::Getter),
        stub.members[0].clone(),
        stub.members[9].clone(),
        stub.members[10].clone(),
        MemberStub::default(),
    ] {
        assert!(property_of(&stub, &rejected).is_none());
    }
}
