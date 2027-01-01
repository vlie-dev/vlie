// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::{FunctionLoc, Pat, Stmt, function_body};
use vlie_item_tree::MemberItem;
use vlie_name_resolution::constant::{body_constants, field_constant};
use vlie_salsa::TestDb;
use vlie_type_model::constant::Constant;

const SOURCE: &str = r#"
class C {
    static final int A = 1 + 2;
    static final byte B = 10;
    static final String S = "x" + A + 'c' + 1.5f + true;
    static final int NOT = Integer.parseInt("1");
    int notFinal = 3;
    static final long L = A * 2L;
    static final int T = true ? B : 1000;
    static final short SH = (short) 70000;
    static final int FROM_I = I.K + C.A;
    static final int VIA_NESTED = I.K;
    static final int VIA_OWN = C.A;
    static final char CH = (char) (B + 'a');
    static final boolean LESS = 1 < 2;
    static final int ONE = 1;
    static final int ONE_PLUS = ONE + 1;
    static boolean flag;
    static final boolean SHORT_CIRCUIT = false && flag;
    interface I { int K = 5; }
    void m() {
        final int x = A + 1;
        int y = 2;
        final var z = x * 2;
        long r = x + y;
        int div = 1 / 0;
        boolean cmp = 1.0 / 0 > 1e308;
    }
}
"#;

/// The values javac 25 folds for these constant variables, and none for
/// a field or local that isn't one (JLS 4.12.4, 15.29).
#[test]
fn constant_variables_fold_as_javac_folds_them() {
    // A `String` constant needs `java.lang.String` to resolve; the test
    // database has no JDK, so a source declaration stands in for it.
    let mut db = TestDb::new();
    let (sf, _) = db.add_java(SOURCE);
    db.add_java("package java.lang; public final class String {}");
    db.seal_workspace();
    let db = db.db();
    let class = vlie_declaration_index::resolve_type_id(db, "", "C").unwrap();
    let field = |name: &str| {
        let decl = vlie_declaration_index::type_decl(db, class);
        let index = decl
            .members(db)
            .iter()
            .find(|m| m.name.as_str() == name)
            .unwrap()
            .member_index;
        field_constant(db, sf.file_id(db), class, index)
    };
    assert_eq!(field("A"), Some(Constant::Int(3)));
    assert_eq!(field("B"), Some(Constant::Byte(10)));
    assert_eq!(field("S"), Some(Constant::String("x3c1.5true".into())));
    assert_eq!(field("NOT"), None);
    assert_eq!(field("notFinal"), None);
    assert_eq!(field("L"), Some(Constant::Long(6)));
    assert_eq!(field("T"), Some(Constant::Int(10)));
    assert_eq!(field("SH"), Some(Constant::Short(4464)));
    assert_eq!(field("VIA_OWN"), Some(Constant::Int(3)));
    assert_eq!(field("VIA_NESTED"), Some(Constant::Int(5)));
    assert_eq!(field("FROM_I"), Some(Constant::Int(8)));
    assert_eq!(field("CH"), Some(Constant::Char(u16::from(b'k'))));
    // `1 < 2` and `K + 1` are constant expressions; `false && flag` isn't,
    // because a non-constant operand makes the whole one non-constant.
    assert_eq!(field("LESS"), Some(Constant::Boolean(true)));
    assert_eq!(field("ONE_PLUS"), Some(Constant::Int(2)));
    assert_eq!(field("SHORT_CIRCUIT"), None);

    // The locals of `m`, the class's member after its fields and `I`.
    let method_index = vlie_declaration_index::type_decl(db, class)
        .members(db)
        .iter()
        .find(|m| m.name.as_str() == "m")
        .unwrap()
        .member_index;
    let func = FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(0),
        method_index,
    );
    let bwsm = function_body(db, func);
    let consts = body_constants(db, func);
    let init_of = |name: &str| {
        bwsm.body.stmts.iter().find_map(|(_, stmt)| match stmt {
            Stmt::Let {
                pat,
                initializer: Some(init),
                ..
            } => match &bwsm.body.pats[*pat] {
                vlie_hir_queries::Pat::Bind { binding, .. }
                    if bwsm.body.bindings[*binding].name.as_str() == name =>
                {
                    Some(consts.get(*init).cloned())
                }
                _ => None,
            },
            _ => None,
        })
    };
    assert_eq!(init_of("x"), Some(Some(Constant::Int(4))));
    assert_eq!(init_of("y"), Some(Some(Constant::Int(2))));
    assert_eq!(init_of("z"), Some(Some(Constant::Int(8))));
    // `y` isn't `final`, so `x + y` reads no constant variable.
    assert_eq!(init_of("r"), Some(None));
    // An integer division by zero is no constant expression.
    assert_eq!(init_of("div"), Some(None));
    assert_eq!(init_of("cmp"), Some(Some(Constant::Boolean(true))));
}

/// Fields whose initializers read each other recover as not constant.
#[test]
fn a_loop_of_field_initializers_is_not_constant() {
    let (mut db, sf) = TestDb::single_java(
        "class D { static final int P = Q + 1; static final int Q = P + 1; }",
    );
    db.seal_workspace();
    let db = db.db();
    let class = vlie_declaration_index::resolve_type_id(db, "", "D").unwrap();
    assert_eq!(field_constant(db, sf.file_id(db), class, 0), None);
    assert_eq!(field_constant(db, sf.file_id(db), class, 1), None);
}

#[test]
fn java_type_name_constant_respects_local_shadowing_and_static_modifier() {
    const JAVA_SRC: &str = r#"
class Holder {
    static final int STAT = 7;
    final int INST = 9;
    interface Iface {
        int IFACE_CONST = 11;
    }
    static final int OK_STATIC = Holder.STAT;
    static final int OK_IFACE = Iface.IFACE_CONST;
    static final int BAD_INSTANCE = Holder.INST;
    void m() {
        int unshadowed = Holder.STAT;
        Holder Holder = new Holder();
        int shadowed = Holder.STAT;
        int instAccess = Holder.INST;
    }
}
"#;
    let (mut db, sf) = TestDb::single_java(JAVA_SRC);
    db.seal_workspace();
    let db = db.db();
    let class = vlie_declaration_index::resolve_type_id(db, "", "Holder").unwrap();
    let field = |name: &str| {
        let decl = vlie_declaration_index::type_decl(db, class);
        let index = decl
            .members(db)
            .iter()
            .find(|m| m.name.as_str() == name)
            .unwrap()
            .member_index;
        field_constant(db, sf.file_id(db), class, index)
    };
    assert_eq!(field("OK_STATIC"), Some(Constant::Int(7)));
    assert_eq!(field("OK_IFACE"), Some(Constant::Int(11)));
    assert_eq!(
        field("BAD_INSTANCE"),
        None,
        "TypeName.Identifier must not fold a non-static field"
    );

    let method_index = vlie_declaration_index::type_decl(db, class)
        .members(db)
        .iter()
        .find(|m| m.name.as_str() == "m")
        .unwrap()
        .member_index;
    let func = FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(0),
        method_index,
    );
    let bwsm = function_body(db, func);
    let consts = body_constants(db, func);
    let init_of = |name: &str| {
        bwsm.body.stmts.iter().find_map(|(_, stmt)| match stmt {
            Stmt::Let {
                pat,
                initializer: Some(init),
                ..
            } => match &bwsm.body.pats[*pat] {
                Pat::Bind { binding, .. }
                    if bwsm.body.bindings[*binding].name.as_str() == name =>
                {
                    Some(consts.get(*init).cloned())
                }
                _ => None,
            },
            _ => None,
        })
    };
    assert_eq!(init_of("unshadowed"), Some(Some(Constant::Int(7))));
    assert_eq!(
        init_of("shadowed"),
        Some(None),
        "a local variable named `Holder` shadows `TypeName` in `Holder.STAT` (JLS 6.5.2)"
    );
    assert_eq!(init_of("instAccess"), Some(None));
}

#[test]
fn local_and_anonymous_duplicate_fields_resolve_each_member_index_to_own_initializer() {
    const SRC: &str = r#"
class Outer {
    void localDup() {
        class Local {
            static final int X = 1;
            static final int X = 2;
        }
    }
    void localEnumDup() {
        enum LocalEnum {
            A;
            static final int A = 7;
        }
    }
    void anonDup() {
        Object o = new Object() {
            static final int X = 10;
            static final int X = 20;
        };
    }
}
"#;
    let (mut db, sf) = TestDb::single_java(SRC);
    db.seal_workspace();
    let db = db.db();
    let file = sf.file_id(db);
    let outer = vlie_declaration_index::resolve_type_id(db, "", "Outer").unwrap();
    let method_loc = |name: &str| {
        let idx = vlie_declaration_index::type_decl(db, outer)
            .members(db)
            .iter()
            .find(|m| m.name.as_str() == name)
            .unwrap()
            .member_index;
        FunctionLoc::of_member(db, file, vlie_declaration_types::ItemLoc::top_level(0), idx)
    };

    // 1. DeclOrigin::Local with duplicate FIELD_DECLs sharing a name.
    let local_func = method_loc("localDup");
    let local_body = function_body(db, local_func);
    let local_tid = vlie_hir_queries::local_class_type_id(db, &local_body.body, local_func, 0).unwrap();
    let local_members = vlie_hir_queries::local_or_anon_members(db, local_tid).unwrap();
    let local_x_indices: Vec<u32> = local_members
        .iter()
        .enumerate()
        .filter_map(|(i, m)| match m {
            MemberItem::Field(f) if f.name.as_str() == "X" => Some(i as u32),
            _ => None,
        })
        .collect();
    assert_eq!(local_x_indices.len(), 2);
    assert_eq!(
        field_constant(db, file, local_tid, local_x_indices[0]),
        Some(Constant::Int(1))
    );
    assert_eq!(
        field_constant(db, file, local_tid, local_x_indices[1]),
        Some(Constant::Int(2))
    );

    // 2. DeclOrigin::Local enum with ENUM_CONSTANT + field sharing a name.
    let enum_func = method_loc("localEnumDup");
    let enum_body = function_body(db, enum_func);
    let enum_tid = vlie_hir_queries::local_class_type_id(db, &enum_body.body, enum_func, 0).unwrap();
    let enum_members = vlie_hir_queries::local_or_anon_members(db, enum_tid).unwrap();
    let enum_field_idx = enum_members
        .iter()
        .enumerate()
        .find_map(|(i, m)| match m {
            MemberItem::Field(f) if f.name.as_str() == "A" => Some(i as u32),
            _ => None,
        })
        .expect("field A in LocalEnum");
    assert_eq!(
        field_constant(db, file, enum_tid, enum_field_idx),
        Some(Constant::Int(7))
    );

    // 3. DeclOrigin::Anonymous with duplicate FIELD_DECLs sharing a name.
    let anon_func = method_loc("anonDup");
    let anon_tid = vlie_hir_queries::anonymous_class_type_id(db, anon_func, 0);
    let anon_members = vlie_hir_queries::local_or_anon_members(db, anon_tid).unwrap();
    let anon_x_indices: Vec<u32> = anon_members
        .iter()
        .enumerate()
        .filter_map(|(i, m)| match m {
            MemberItem::Field(f) if f.name.as_str() == "X" => Some(i as u32),
            _ => None,
        })
        .collect();
    assert_eq!(anon_x_indices.len(), 2);
    assert_eq!(
        field_constant(db, file, anon_tid, anon_x_indices[0]),
        Some(Constant::Int(10))
    );
    assert_eq!(
        field_constant(db, file, anon_tid, anon_x_indices[1]),
        Some(Constant::Int(20))
    );
}
