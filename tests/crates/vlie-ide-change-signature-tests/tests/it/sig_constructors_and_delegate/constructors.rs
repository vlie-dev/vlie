// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests covering `signature/constructors.rs`: explicit `new`,
//! `this(...)`, `super(...)`, enum constants, anonymous and local classes,
//! implicit `super()` insertion/refusals, Kotlin supertype and secondary
//! constructor delegations, record constructors, and constructor option
//! refusals.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_formatter::FormatOptions;
use vlie_ide_change_signature::refactor_signature::options::{AccessModifier, ParameterChange};
use vlie_ide_change_signature::refactor_signature::{
    ChangeSignature, ChangeSignatureOptions, OPT_ACCESS, OPT_KEEP_DELEGATING_OVERLOAD,
    OPT_KEEP_SIDE_EFFECTS, OPT_PARAMETERS, OPT_THROWS, change_signature, option_specs,
};
use vlie_ide_edit::code_action_api::{CodeActionProvider, Refusal};
use vlie_ide_edit::transaction::TransactionError;

use super::{
    added, apply_options, assert_changes, assert_refuses_reason, existing, find_symbol, workspace,
};

#[test]
fn java_new_this_and_super_calls_update_across_files() {
    let src = "\
package p;
public class Base {
    public Base(int a, String b) {}
    public Base() { this(1, \"x\"); }
}
// file: p/Sub.java
package p;
public class Sub extends Base {
    public Sub(int a) { super(a, \"sub\"); }
}
// file: q/Use.java
package q;
import p.Base;
public class Use {
    Base make() { return new Base(2, \"use\"); }
}";
    let opts = ChangeSignatureOptions {
        parameters: Some(vec![
            existing(1),
            existing(0),
            added("boolean", "flag", "true"),
        ]),
        ..Default::default()
    };
    let out = apply_options("p/Base.java", src, "Base(int a", &opts).unwrap();
    assert!(
        out.contains("public Base(String b, int a, boolean flag)"),
        "{out}"
    );
    assert!(out.contains("this(\"x\", 1, true);"), "{out}");
    assert!(out.contains("super(\"sub\", a, true);"), "{out}");
    assert!(out.contains("new Base(\"use\", 2, true);"), "{out}");
}

#[test]
fn anonymous_class_creation_updates_constructor_args_without_implicit_refusal() {
    let src = "\
class Base {
    Base(int a) {}
    int value() { return 1; }
}
class Use {
    Base make() {
        return new Base(42) {
            @Override
            int value() { return 2; }
        };
    }
}";
    assert_changes(
        "Base.java",
        src,
        "Base(int a)",
        &[("parameters", "#0, String tag = \"anon\"")],
        &["Base(int a, String tag)", "new Base(42, \"anon\") {"],
    );

    // Zero-arg constructor with an anonymous subclass: anonymous class writes
    // its own argument list, so `rewrite_implicit_super_calls` skips it.
    let zero_arg = "\
class Base {
    Base() {}
    int value() { return 0; }
}
class Use {
    Base make() {
        return new Base() {
            @Override
            int value() { return 7; }
        };
    }
}";
    assert_changes(
        "Base.java",
        zero_arg,
        "Base()",
        &[("parameters", "int seed = 9")],
        &["Base(int seed)", "new Base(9) {"],
    );
}

#[test]
fn enum_constants_with_and_without_argument_lists_update_selectively() {
    let with_args = "\
enum Level {
    LOW(1, \"lo\"),
    HIGH(9, \"hi\") {
        @Override
        public String toString() { return \"HIGH\"; }
    };
    Level(int code, String label) {}
}";
    assert_changes(
        "Level.java",
        with_args,
        "Level(int code",
        &[("parameters", "#1, #0, boolean active = true")],
        &[
            "Level(String label, int code, boolean active)",
            "LOW(\"lo\", 1, true)",
            "HIGH(\"hi\", 9, true) {",
        ],
    );

    // Bare constants (`A`) and empty-paren constants (`B()`) calling a 0-arg
    // enum constructor receive the default, while another overload stays put.
    let bare_and_overloaded = "\
enum Kind {
    A,
    B(),
    C(\"keep\");
    Kind() {}
    Kind(String name) {}
}";
    assert_changes(
        "Kind.java",
        bare_and_overloaded,
        "Kind()",
        &[("parameters", "int id = 0")],
        &["Kind(int id)", "A(0)", "B(0)", "C(\"keep\")"],
    );
}

#[test]
fn implicit_super_inserts_in_single_line_multiline_tab_and_importing_subclasses() {
    let src = "\
package p;
public class Base {
    public Base() {}
}
// file: p/Tag.java
package p;
public class Tag {
    public Tag() {}
}
// file: q/EmptyBody.java
package q;
import p.Base;
public class EmptyBody extends Base {
    public EmptyBody() {}
}
// file: q/InlineBody.java
package q;
import p.Base;
public class InlineBody extends Base {
    public InlineBody() { int x = 1; }
}
// file: q/MultiLineSpaces.java
package q;
import p.Base;
public class MultiLineSpaces extends Base {
    public MultiLineSpaces() {
        int x = 1;
    }
}
// file: q/MultiLineTabs.java
package q;
import p.Base;
public class MultiLineTabs extends Base {
\tpublic MultiLineTabs() {
\t\tint x = 1;
\t}
}";
    let opts = ChangeSignatureOptions {
        parameters: Some(vec![added("Tag", "tag", "new Tag()")]),
        ..Default::default()
    };
    let out = apply_options("p/Base.java", src, "Base()", &opts).unwrap();
    assert!(out.contains("public Base(Tag tag)"), "{out}");
    assert!(
        out.contains("public EmptyBody() { super(new Tag()); }"),
        "{out}"
    );
    assert!(
        out.contains("public InlineBody() { super(new Tag()); int x = 1; }"),
        "{out}"
    );
    assert!(
        out.contains("public MultiLineSpaces() {\n        super(new Tag());\n        int x = 1;"),
        "{out}"
    );
    assert!(
        out.contains("\tpublic MultiLineTabs() {\n\t\tsuper(new Tag());\n\t\tint x = 1;"),
        "{out}"
    );
    assert!(out.matches("import p.Tag;").count() >= 4, "{out}");
}

#[test]
fn implicit_super_skips_explicit_delegations_and_updates_local_subclasses() {
    let src = "\
class Base {
    Base() {}
}
class Sub extends Base {
    Sub() {
        int a = 1;
    }
    Sub(int x) {
        this();
    }
    Sub(String s) {
        super();
    }
}
class Host {
    void build() {
        class Local extends Base {
            Local() {}
        }
        new Local();
    }
}";
    let opts = ChangeSignatureOptions {
        parameters: Some(vec![added("int", "seed", "5")]),
        ..Default::default()
    };
    let out = apply_options("Base.java", src, "Base()", &opts).unwrap();
    assert!(out.contains("Base(int seed)"), "{out}");
    assert!(out.contains("Sub() {\n        super(5);"), "{out}");
    assert!(
        out.contains("Sub(int x) {\n        this();\n    }"),
        "{out}"
    );
    assert!(
        out.contains("Sub(String s) {\n        super(5);\n    }"),
        "{out}"
    );
    assert!(out.contains("Local() { super(5); }"), "{out}");
}

#[test]
fn implicit_super_refuses_default_constructor_subclass_unless_delegating() {
    let src = "\
class Base {
    Base() {}
}
class Sub extends Base {}";
    assert_refuses_reason(
        "Base.java",
        src,
        "Base()",
        &[("parameters", "int x = 0")],
        "calls the constructor without naming it; write that call first",
    );
    assert_changes(
        "Base.java",
        src,
        "Base()",
        &[
            ("parameters", "int x = 0"),
            ("keep_delegating_overload", "true"),
        ],
        &[
            "Base(int x)",
            "Base() { this(0); }",
            "class Sub extends Base {}",
        ],
    );
}

#[test]
fn implicit_super_checked_exception_and_access_narrowing_in_subclasses() {
    let default_sub_exc = "\
class MyErr extends Exception {}
class Base {
    Base() {}
}
class Sub extends Base {}";
    let add_err = ChangeSignatureOptions {
        throws: Some(vec!["MyErr".into()]),
        ..Default::default()
    };
    let unhandled_err = Err(TransactionError::Refused(Refusal::UnhandledException(
        SmolStr::new_static("MyErr"),
    )));
    assert_eq!(
        apply_options("Base.java", default_sub_exc, "Base()", &add_err),
        unhandled_err
    );

    // Delegating overload still declares `throws MyErr`, so default subclass fails.
    let add_err_delegate = ChangeSignatureOptions {
        parameters: Some(vec![added("int", "a", "0")]),
        throws: Some(vec!["MyErr".into()]),
        keep_delegating_overload: true,
        ..Default::default()
    };
    assert_eq!(
        apply_options("Base.java", default_sub_exc, "Base()", &add_err_delegate),
        unhandled_err
    );

    // Explicit subclass constructor: refused without `throws`, allowed with it.
    let explicit_unhandled = "\
class MyErr extends Exception {}
class Base { Base() {} }
class Sub extends Base { Sub() {} }";
    assert_eq!(
        apply_options("Base.java", explicit_unhandled, "Base()", &add_err),
        unhandled_err
    );

    let explicit_handled = "\
class MyErr extends Exception {}
class Base { Base() {} }
class Sub extends Base { Sub() throws MyErr {} }";
    let handled = apply_options("Base.java", explicit_handled, "Base()", &add_err).unwrap();
    assert!(handled.contains("Base() throws MyErr"), "{handled}");

    // Narrowing `public Base()` to package-private refuses for cross-package
    // subclasses with implicit `super()`, unless a delegating overload keeps `public`.
    let cross_pkg_default = "\
package p;
public class Base { public Base() {} }
// file: q/Sub.java
package q;
import p.Base;
public class Sub extends Base {}";
    let cross_pkg_explicit = "\
package p;
public class Base { public Base() {} }
// file: q/Sub.java
package q;
import p.Base;
public class Sub extends Base { public Sub() {} }";
    let narrow_pkg = ChangeSignatureOptions {
        access: Some(AccessModifier::Package),
        ..Default::default()
    };
    for src in [cross_pkg_default, cross_pkg_explicit] {
        assert_eq!(
            apply_options("p/Base.java", src, "Base()", &narrow_pkg),
            Err(TransactionError::Refused(Refusal::InvalidAccess))
        );
    }

    let narrow_with_delegate = ChangeSignatureOptions {
        access: Some(AccessModifier::Package),
        parameters: Some(vec![added("int", "a", "0")]),
        keep_delegating_overload: true,
        ..Default::default()
    };
    let kept = apply_options(
        "p/Base.java",
        cross_pkg_default,
        "Base()",
        &narrow_with_delegate,
    )
    .unwrap();
    assert!(kept.contains("public Base() { this(0); }"), "{kept}");
}

#[test]
fn implicit_super_vararg_only_addition_and_single_vararg_constructor() {
    // Adding only a vararg parameter with empty default needs no arguments.
    let zero_to_vararg = "class Base { Base() {} }\nclass Sub extends Base {}";
    let add_empty_vararg = ChangeSignatureOptions {
        parameters: Some(vec![ParameterChange::Added {
            ty: "int".into(),
            name: "xs".into(),
            default_value: "".into(),
            is_vararg: true,
        }]),
        ..Default::default()
    };
    let ok = apply_options("Base.java", zero_to_vararg, "Base()", &add_empty_vararg).unwrap();
    assert!(ok.contains("Base(int... xs)"), "{ok}");

    // Single-vararg constructor `Base(int... xs)` also takes 0 args implicitly.
    let vararg_explicit = "class Base { Base(int... xs) {} }\nclass Sub extends Base { Sub() {} }";
    let prepend = ChangeSignatureOptions {
        parameters: Some(vec![added("int", "head", "1"), existing(0)]),
        ..Default::default()
    };
    let rewritten = apply_options("Base.java", vararg_explicit, "Base(int...", &prepend).unwrap();
    assert!(
        rewritten.contains("Base(int head, int... xs)"),
        "{rewritten}"
    );
    assert!(rewritten.contains("Sub() { super(1); }"), "{rewritten}");

    let vararg_default = "class Base { Base(int... xs) {} }\nclass Sub extends Base {}";
    assert_refuses_reason(
        "Base.java",
        vararg_default,
        "Base(int...",
        &[("parameters", "int head = 1, #0")],
        "calls the constructor without naming it; write that call first",
    );
}

#[test]
fn kotlin_supertype_object_and_secondary_constructor_delegations_update() {
    let src = "\
package p;
public class Base<T> {
    public Base(int a) {}
}
// file: p/Sub.kt
package p
class K : Base<String>(1)
object Singleton : Base<String>(2)
class Sec : Base<String> {
    constructor(x: Int) : super(x)
    constructor() : this(3)
}
fun make(): Base<String> = object : Base<String>(4) {}";
    let opts = ChangeSignatureOptions {
        parameters: Some(vec![existing(0), added("String", "tag", "\"k\"")]),
        ..Default::default()
    };
    let out = apply_options("p/Base.java", src, "Base(int a)", &opts).unwrap();
    assert!(out.contains("public Base(int a, String tag)"), "{out}");
    assert!(out.contains("class K : Base<String>(1, \"k\")"), "{out}");
    assert!(
        out.contains("object Singleton : Base<String>(2, \"k\")"),
        "{out}"
    );
    assert!(
        out.contains("constructor(x: Int) : super(x, \"k\")"),
        "{out}"
    );
    assert!(out.contains("constructor() : this(3)"), "{out}");
    assert!(out.contains("object : Base<String>(4, \"k\") {}"), "{out}");
}

#[test]
fn kotlin_ambiguous_overload_and_implicit_delegation_refusals() {
    let ambiguous = "\
package p;
public class Base {
    public Base(int a) {}
    public Base(String s) {}
}
// file: p/K.kt
package p
class K : Base(1)";
    let add_flag = ChangeSignatureOptions {
        parameters: Some(vec![existing(0), added("boolean", "flag", "true")]),
        ..Default::default()
    };
    assert_eq!(
        apply_options("p/Base.java", ambiguous, "Base(int a)", &add_flag),
        Err(TransactionError::Refused(Refusal::UnresolvedCall))
    );

    let implicit_kt = "\
package p;
public class Base { public Base() {} }
// file: p/K.kt
package p
class K : Base { constructor() {} }";
    assert_refuses_reason(
        "p/Base.java",
        implicit_kt,
        "Base()",
        &[("parameters", "int x = 0")],
        "calls the constructor without naming it; write that call first",
    );
    assert_changes(
        "p/Base.java",
        implicit_kt,
        "Base()",
        &[
            ("parameters", "int x = 0"),
            ("keep_delegating_overload", "true"),
        ],
        &["public Base(int x)", "public Base() { this(0); }"],
    );

    let explicit_kt = "\
package p;
public class Base { public Base() {} }
// file: p/K.kt
package p
class K : Base { constructor() : super() }";
    assert_changes(
        "p/Base.java",
        explicit_kt,
        "Base()",
        &[("parameters", "int x = 7")],
        &["public Base(int x)", "constructor() : super(7)"],
    );
}

#[test]
fn constructor_visibility_modifiers_and_record_constructors() {
    let vis_src = "package p;\npublic class Item {\n    public Item(int a) {}\n}";
    for (access, expected) in [
        (AccessModifier::Protected, "protected Item(int a)"),
        (AccessModifier::Package, "    Item(int a)"),
        (AccessModifier::Private, "private Item(int a)"),
    ] {
        let out = apply_options(
            "p/Item.java",
            vis_src,
            "Item(int a)",
            &ChangeSignatureOptions {
                access: Some(access),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(out.contains(expected), "{out}");
    }

    // Non-canonical record constructor allows parameter and access changes.
    let record_non_canonical = "\
record Point(int x, int y) {
    Point(int x) { this(x, 0); }
    static Point origin() { return new Point(0); }
}";
    let out = apply_options(
        "Point.java",
        record_non_canonical,
        "Point(int x)",
        &ChangeSignatureOptions {
            access: Some(AccessModifier::Private),
            parameters: Some(vec![existing(0), added("String", "tag", "\"a\"")]),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(out.contains("private Point(int x, String tag)"), "{out}");
    assert!(out.contains("new Point(0, \"a\")"), "{out}");

    // Compact record constructor is neither offered nor accepted.
    let compact = "record Point(int x, int y) {\n    Point { if (x < 0) x = 0; }\n}";
    let writer = workspace("Point.java", compact);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let at = TextSize::try_from(compact.find("Point {").unwrap()).unwrap();
    assert!(
        ChangeSignature
            .offer_range(db, file, TextRange::empty(at))
            .is_empty()
    );
    let (_, sym) = find_symbol(&writer, "Point {");
    assert_eq!(
        change_signature(
            db,
            file,
            sym,
            &ChangeSignatureOptions {
                access: Some(AccessModifier::Public),
                ..Default::default()
            },
            &FormatOptions::default(),
        ),
        Err(TransactionError::Refused(Refusal::SyntaxError))
    );
}

#[test]
fn constructor_refuses_rename_return_type_and_kotlin_constructor_targets() {
    let java_src = "\
class Box {
    Box(int a) {}
    Box() { this(1); }
}
class Sub extends Box { Sub() { super(2); } }
class Use { Box make() { return new Box(3); } }";
    let rename_err = apply_options(
        "Box.java",
        java_src,
        "Box(int a)",
        &ChangeSignatureOptions {
            name: Some("Other".into()),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(
        matches!(
            rename_err,
            TransactionError::Refused(Refusal::InvalidOption(_))
        ) && rename_err
            .to_string()
            .contains("cannot rename a constructor"),
        "{rename_err}"
    );

    let ret_err = apply_options(
        "Box.java",
        java_src,
        "Box(int a)",
        &ChangeSignatureOptions {
            return_type: Some("void".into()),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(
        matches!(
            ret_err,
            TransactionError::Refused(Refusal::InvalidOption(_))
        ) && ret_err
            .to_string()
            .contains("a constructor has no return type"),
        "{ret_err}"
    );

    let writer = workspace("Box.java", java_src);
    let db = writer.test_db().db();
    let (file, sym) = find_symbol(&writer, "Box(int a)");
    let keys: Vec<String> = option_specs(db, file, sym)
        .into_iter()
        .map(|s| s.key.to_string())
        .collect();
    assert_eq!(
        keys,
        vec![
            OPT_ACCESS,
            OPT_PARAMETERS,
            OPT_THROWS,
            OPT_KEEP_DELEGATING_OVERLOAD,
            OPT_KEEP_SIDE_EFFECTS,
        ]
    );
    for needle in ["Box(int a)", "this(1)", "super(2)", "new Box(3)"] {
        let off = TextSize::try_from(java_src.find(needle).unwrap()).unwrap();
        assert!(
            !ChangeSignature
                .offer_range(db, file, TextRange::empty(off))
                .is_empty()
        );
    }

    // Kotlin constructors are not Java targets.
    let kt_src = "class KtBox(val a: Int) {\n    constructor() : this(1)\n}";
    let kt_writer = workspace("KtBox.kt", kt_src);
    let kt_db = kt_writer.test_db().db();
    let kt_file = kt_writer.source_file(0);
    let sec_off = TextSize::try_from(kt_src.find("constructor()").unwrap()).unwrap();
    assert!(
        ChangeSignature
            .offer_range(kt_db, kt_file, TextRange::empty(sec_off))
            .is_empty()
    );
    let (_, kt_sym) = find_symbol(&kt_writer, "constructor()");
    assert!(option_specs(kt_db, kt_file, kt_sym).is_empty());
    assert_eq!(
        change_signature(
            kt_db,
            kt_file,
            kt_sym,
            &ChangeSignatureOptions {
                parameters: Some(vec![added("int", "x", "0")]),
                ..Default::default()
            },
            &FormatOptions::default(),
        ),
        Err(TransactionError::Refused(Refusal::NotACall))
    );
}
