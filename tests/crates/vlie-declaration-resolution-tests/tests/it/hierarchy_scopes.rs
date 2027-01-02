// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a name in a class header and in an expression denotes, by the scopes
//! around it: classes, bodies, their type parameters and the file.

use crate::common::{anonymous, body_of, class, local, local_method, shown, written};
use vlie_declaration_resolution::hierarchy::{body_scopes, class_in_expression};
use vlie_declaration_resolution::{file_import_map, resolved_superclass};
use vlie_hir_queries::FunctionLoc;
use vlie_salsa::{Db, SourceFile, TestDb};

fn superclass_of(db: &dyn Db, path: &str) -> String {
    shown(db, resolved_superclass(db, class(db, path)))
}

fn local_superclass(db: &dyn Db, file: SourceFile, name: &str) -> String {
    shown(db, resolved_superclass(db, local(db, file, name)))
}

#[test]
fn a_java_header_searches_the_classes_around_it_then_the_file() {
    // JLS 6.3, 6.4.1, 8.1.4, 8.5, and javac's `Resolve.findType`.
    for (source, path, expected) in [
        ("class N {} class C extends N {}", "C", "N"),
        // Its own member types are not in scope in its header.
        ("class N {} class C extends N { class N {} }", "C", "N"),
        // A member type of an enclosing class is, at any depth.
        (
            "class N {} class O { class N {} class C extends N {} }",
            "O.C",
            "O.N",
        ),
        (
            "class N {} class O { class N {} class M { class C extends N {} } }",
            "O.M.C",
            "O.N",
        ),
        (
            "class O { class N {} class M { class N {} class C extends N {} } }",
            "O.M.C",
            "O.M.N",
        ),
        // So is an inherited one, which the nearer declared one hides.
        (
            "class S { class N {} } class N {} class O extends S { class C extends N {} }",
            "O.C",
            "S.N",
        ),
        (
            "interface S { class N {} } class N {} class O implements S { class C extends N {} }",
            "O.C",
            "S.N",
        ),
        (
            "class S { class N {} } class O extends S { class N {} class C extends N {} }",
            "O.C",
            "O.N",
        ),
        // A private one of the superclass is not inherited.
        (
            "class S { private class N {} } class N {} class O extends S { class C extends N {} }",
            "O.C",
            "N",
        ),
        // Two inherited ones leave the name ambiguous, which hides the file's.
        (
            "interface S { class N {} } interface R { class N {} } class N {} \
             class O implements S, R { class C extends N {} }",
            "O.C",
            "-",
        ),
        // A type variable hides the file's type, in a static context too, and
        // a declared member type hides it.
        ("class N {} class O<N> { class C extends N {} }", "O.C", "-"),
        (
            "class N {} class O<N> { static class C extends N {} }",
            "O.C",
            "-",
        ),
        // It hides an inherited member type as well, other than in the header
        // of a class directly inside, whose base environment in javac has the
        // members of `O` alone.
        (
            "class S { class N {} } class O<N> extends S { class C extends N {} }",
            "O.C",
            "S.N",
        ),
        (
            "class S { class N {} } class O<N> extends S { class M { class C extends N {} } }",
            "O.M.C",
            "-",
        ),
        (
            "class O<N> { class N {} class C extends N {} }",
            "O.C",
            "O.N",
        ),
        ("class N {} class C<N> extends N {}", "C", "-"),
    ] {
        let (mut db, _) = TestDb::single_java(source);
        db.seal_workspace();
        assert_eq!(superclass_of(db.db(), path), expected, "{path} in {source}");
    }
}

#[test]
fn the_rest_of_a_java_type_name_selects_member_types_of_its_first_name() {
    // JLS 6.5.5.2 and 6.4.2.
    let library = "package n; public class Top { public static class In {} }";
    for (source, path, expected) in [
        ("class C extends n.Top {}", "p.C", "n.Top"),
        ("class C extends n.Top.In {}", "p.C", "n.Top.In"),
        (
            "class O { class N { class In {} } class C extends N.In {} }",
            "p.O.C",
            "p.O.N.In",
        ),
        // A member type of the first name's class can be an inherited one.
        (
            "class S { class In {} } class O { class N extends S {} class C extends N.In {} }",
            "p.O.C",
            "p.S.In",
        ),
        // A type in scope obscures the package, whatever it lacks.
        (
            "class O { class n {} class C extends n.Top {} }",
            "p.O.C",
            "-",
        ),
        // The nearer class hides the one further out that has the member.
        (
            "class N { class In {} } class O { class N {} class C extends N.In {} }",
            "p.O.C",
            "-",
        ),
        // So does a type parameter of the class itself, or of one around it.
        (
            "class N { class In {} } class C<N> extends N.In {}",
            "p.C",
            "-",
        ),
        (
            "class N { class In {} } class O<N> { class C extends N.In {} }",
            "p.O.C",
            "-",
        ),
        ("class C extends n.Top.In.Missing {}", "p.C", "-"),
        // A type variable selects a static member type of its bounds, which
        // are written outside the class that declares it.
        (
            "class S { static class In {} } class O<T extends S> { class C extends T.In {} }",
            "p.O.C",
            "p.S.In",
        ),
        (
            "class S { static class In {} } class O<U extends T, T extends S> { \
             class M { class C extends U.In {} } }",
            "p.O.M.C",
            "p.S.In",
        ),
        (
            "class N { static class In {} } \
             class O<T extends N> { static class N {} class C extends T.In {} }",
            "p.O.C",
            "p.N.In",
        ),
        (
            "class S { static class In {} } class O<T extends S> { class C extends T {} }",
            "p.O.C",
            "-",
        ),
    ] {
        let mut db = TestDb::new();
        db.add_java(library);
        db.add_java(&format!("package p; {source}"));
        db.seal_workspace();
        assert_eq!(superclass_of(db.db(), path), expected, "{path} in {source}");
    }
}

#[test]
fn a_kotlin_header_searches_the_classes_around_it_then_the_file() {
    // kotlinc's `FirSupertypeResolverVisitor`: the type parameters, then the
    // nested classifiers, those of the companion object, and those of the
    // superclasses. An interface passes no classifier on.
    for (source, path, expected) in [
        ("open class N\nclass C : N()", "C", "N"),
        ("open class N\nclass C : N() { open class N }", "C", "N"),
        (
            "open class N\nclass O { open class N\n class C : N() }",
            "O.C",
            "O.N",
        ),
        (
            "open class N\nclass O { open class N\n class M { class C : N() } }",
            "O.M.C",
            "O.N",
        ),
        (
            "open class N\nopen class S { open class N }\nclass O : S() { class C : N() }",
            "O.C",
            "S.N",
        ),
        (
            "open class S { open class N }\nopen class R : S()\nclass O : R() { class C : N() }",
            "O.C",
            "S.N",
        ),
        (
            "open class S { open class N }\nopen class R : S() { open class N }\n\
             class O : R() { class C : N() }",
            "O.C",
            "R.N",
        ),
        (
            "open class N\ninterface S { open class N }\nclass O : S { class C : N() }",
            "O.C",
            "N",
        ),
        (
            "interface S { open class N }\nclass O : S { class C : N() }",
            "O.C",
            "-",
        ),
        // So the superclass's is the one, and nothing is ambiguous.
        (
            "open class S { open class N }\ninterface R { open class N }\n\
             class O : S(), R { class C : N() }",
            "O.C",
            "S.N",
        ),
        // A private classifier of the superclass is passed over.
        (
            "open class N\nopen class S { private open class N }\nclass O : S() { class C : N() }",
            "O.C",
            "N",
        ),
        // The companion object's come before the superclass's.
        (
            "open class S { open class N }\n\
             class O : S() { companion object { open class N }\n class C : N() }",
            "O.C",
            "O.Companion.N",
        ),
        (
            "open class N\nopen class S { companion object { open class N } }\n\
             class O : S() { class C : N() }",
            "O.C",
            "N",
        ),
        // The companion object's own header doesn't see them.
        (
            "open class N\nclass O { companion object : N() { open class N } }",
            "O.Companion",
            "N",
        ),
    ] {
        let (mut db, _) = TestDb::single_kotlin(source);
        db.seal_workspace();
        assert_eq!(superclass_of(db.db(), path), expected, "{path} in {source}");
    }
}

#[test]
fn a_kotlin_type_parameter_hides_classifiers_only_from_classes_that_capture_it() {
    for (source, path, expected) in [
        // `inner` captures the parameter, which hides even a nested class.
        (
            "open class N\nclass O<N> { inner class C : N() }",
            "O.C",
            "-",
        ),
        (
            "class O<N> { open class N\n inner class C : N() }",
            "O.C",
            "-",
        ),
        (
            "class O<N> { inner class M { inner class C : N() } }\nopen class N",
            "O.M.C",
            "-",
        ),
        // Another class doesn't, and sees what is further out.
        ("open class N\nclass O<N> { class C : N() }", "O.C", "N"),
        ("class O<N> { open class N\n class C : N() }", "O.C", "O.N"),
        (
            "open class N\nclass O<N> { class M { inner class C : N() } }",
            "O.M.C",
            "N",
        ),
        ("open class N\nclass O<N> { object C : N() }", "O.C", "N"),
        // The class's own parameter hides the name in its header either way.
        ("open class N\nclass C<N> : N()", "C", "-"),
        (
            "open class N { open class In }\nclass C<N> : N.In()",
            "C",
            "N.In",
        ),
        (
            "open class N { open class In }\nclass O<N> { inner class C : N.In() }",
            "O.C",
            "N.In",
        ),
    ] {
        let (mut db, _) = TestDb::single_kotlin(source);
        db.seal_workspace();
        assert_eq!(superclass_of(db.db(), path), expected, "{path} in {source}");
    }
}

#[test]
fn a_qualified_kotlin_name_follows_declared_classifiers_from_the_scope_that_has_them() {
    // kotlinc's `FirTypeResolverImpl.resolveSymbol` looks the rest of the name
    // up by class id, so an inherited classifier has no qualified name, and a
    // scope whose class lacks the rest leaves the name to the next one.
    let library = "package n\nopen class Top { open class In }\nopen class Sub : Top()";
    for (source, path, expected) in [
        ("class C : n.Top()", "p.C", "n.Top"),
        ("class C : n.Top.In()", "p.C", "n.Top.In"),
        ("class C : n.Sub.In()", "p.C", "-"),
        (
            "open class S { open class In }\nopen class N : S()\nclass C : N.In()",
            "p.C",
            "-",
        ),
        (
            "class O { class N { open class In }\n class M { class N\n class C : N.In() } }",
            "p.O.M.C",
            "p.O.N.In",
        ),
        (
            "open class A { class N { open class In } }
             open class B : A() { class N }
             class O : B() { class C : N.In() }",
            "p.O.C",
            "p.A.N.In",
        ),
        (
            "open class A { class N { open class In } }
             class O : A() { class N\n class C : N.In() }",
            "p.O.C",
            "p.A.N.In",
        ),
        (
            "class O { class N\n companion object { class N { open class In } }
             class C : N.In() }",
            "p.O.C",
            "p.O.Companion.N.In",
        ),
        ("class O { class n\n class C : n.Top() }", "p.O.C", "n.Top"),
        ("class C : n.Top.Missing()", "p.C", "-"),
    ] {
        let mut db = TestDb::new();
        db.add_kotlin(library);
        db.add_kotlin(&format!("package p\n{source}"));
        db.seal_workspace();
        assert_eq!(superclass_of(db.db(), path), expected, "{path} in {source}");
    }
}

#[test]
fn a_kotlin_header_names_the_class_a_typealias_stands_for() {
    for (source, path, expected) in [
        ("open class B\ntypealias A = B\nclass C : A()", "C", "B"),
        (
            "open class B\nclass O { typealias A = B\n class C : A() }",
            "O.C",
            "B",
        ),
        (
            "open class B\nopen class S { typealias A = B }\nclass O : S() { class C : A() }",
            "O.C",
            "B",
        ),
        (
            "open class B\nclass O { typealias A = B }\nclass C : O.A()",
            "C",
            "B",
        ),
        (
            "open class B\nopen class A\nclass O { typealias A = B\n class C : A() }",
            "O.C",
            "B",
        ),
        ("class O { typealias A = A\n class C : A() }", "O.C", "-"),
        // The alias of the function type is the class of that type.
        (
            "typealias F = (Int) -> Unit\nabstract class C : F",
            "C",
            "kotlin.Any",
        ),
    ] {
        let (mut db, _) = TestDb::single_kotlin(source);
        db.seal_workspace();
        assert_eq!(superclass_of(db.db(), path), expected, "{path} in {source}");
    }
}

#[test]
fn a_java_class_in_a_body_sees_the_local_classes_in_scope_where_it_is_declared() {
    // JLS 6.3: a local class is in scope in the rest of its block, itself
    // included, and a nearer one hides a farther one and the members around.
    let (mut db, file) = TestDb::single_java(
        "class N {}
         class Member { class Kept {} }
         class Host extends Member {
           class Declared {}
           class Shadowed {}
           <T> void f() {
             class Early extends N {}
             { class N {} class InBlock extends N {} }
             class AfterBlock extends N {}
             class Shadowed {}
             class OfMethod extends Shadowed {}
             class OfClass extends Declared {}
             class OfSuper extends Kept {}
             class OfVariable extends T {}
             class Own<N> extends N {}
             class Outer { class Inner extends Late {} class Peer extends Inner {} }
             class Late {}
             class AfterLate extends Late {}
             class Self { class Again extends Self {} }
             class Path extends Outer.Inner {}
             class Lacking extends Shadowed.Missing {}
             class Array {} class OfArray extends Array {}
           }
         }",
    );
    db.seal_workspace();
    let db = db.db();
    for (name, expected) in [
        ("Early", "N"),
        ("AfterBlock", "N"),
        ("OfMethod", "Shadowed"),
        ("OfClass", "Host.Declared"),
        ("OfSuper", "Member.Kept"),
        ("OfVariable", "-"),
        ("Own", "-"),
        ("Inner", "-"),
        ("Peer", "Outer.Inner"),
        ("AfterLate", "Late"),
        ("Again", "Self"),
        ("Path", "Outer.Inner"),
        ("Lacking", "-"),
    ] {
        assert_eq!(local_superclass(db, file, name), expected, "{name}");
    }
    let in_block = resolved_superclass(db, local(db, file, "InBlock"));
    assert_eq!(in_block, Some(local(db, file, "N")), "the block's own N");
    assert_eq!(
        resolved_superclass(db, local(db, file, "OfMethod")),
        Some(local(db, file, "Shadowed")),
        "the local class hides the member class of its name"
    );
}

#[test]
fn a_type_parameter_hides_names_in_the_bodies_and_classes_inside_it() {
    let (mut db, file) = TestDb::single_java(
        "class T {}
         class C<T> { void f() { class InClass extends T {} } }
         class Bound { static class Kept {} }
         class OfBound<V extends Bound> {
           void f() { class OfClassBound extends V.Kept {} }
           <T extends V> void g() { class OfMethodBound extends T.Kept {} }
         }
         class M {
           <T> void f() { Object o = new Object() { void g() { class Deep extends T {} } }; }
           void g() { class Free extends T {} }
           <T> M() { class InConstructor extends T {} }
           <T> void h() { class T {} class Hidden extends T {} }
           void i() { class P<T> { class InLocal extends T {} } }
           void j() { class P { <T> P() { class InLocalConstructor extends T {} } } }
         }",
    );
    db.seal_workspace();
    let db = db.db();
    for (name, expected) in [
        ("InClass", "-"),
        ("Deep", "-"),
        ("Free", "T"),
        ("InConstructor", "-"),
        ("InLocal", "-"),
        ("InLocalConstructor", "-"),
        ("OfClassBound", "Bound.Kept"),
        ("OfMethodBound", "Bound.Kept"),
    ] {
        assert_eq!(local_superclass(db, file, name), expected, "{name}");
    }
    assert_eq!(
        resolved_superclass(db, local(db, file, "Hidden")),
        Some(local(db, file, "T")),
        "a local class hides the type variable of its method"
    );
}

#[test]
fn a_java_header_in_a_body_reads_the_members_around_it_before_the_outer_blocks() {
    // javac's `TypeEnter.baseEnv` starts a header with the local classes of
    // its own block, and then has the members of the class around it, before
    // the type variables of the method and the classes of the blocks outside.
    let (mut db, file) = TestDb::single_java(
        "class S { static class N {} }
         class M1 { static class N {} <N> void m() { class OverVariable extends N {} } }
         class M2 extends S { <N> void m() { class OverVariableToo extends N {} } }
         class M3 extends S { void m() { class N {} { class OverOuterBlock extends N {} } } }
         class M4 extends S { void m() { class N {} class SameBlock extends N {} } }
         class M5 { <N> void m() { class L extends S { class OfLocal extends N {} } } }
         class M6 extends S { void m() { class N {} class L { class InLocal extends N {} } } }
         class M7 extends S { void m() { class N {} Object o = new N() {}; } }",
    );
    db.seal_workspace();
    let db = db.db();
    for (name, expected) in [
        ("OverVariable", "M1.N"),
        ("OverVariableToo", "S.N"),
        ("OverOuterBlock", "S.N"),
        ("SameBlock", "N"),
        ("OfLocal", "S.N"),
        ("InLocal", "N"),
    ] {
        assert_eq!(local_superclass(db, file, name), expected, "{name}");
    }
    let object = anonymous(db, file, |_| true);
    assert_eq!(shown(db, resolved_superclass(db, object)), "N");
}

#[test]
fn a_kotlin_class_in_a_body_sees_what_kotlinc_puts_in_scope_there() {
    let (mut db, file) = TestDb::single_kotlin(
        "open class N
         open class T { open class In }
         open class S { open class Kept\n private open class N\n typealias Al = Kept }
         interface R { open class Passed }
         class Host : S() {
           open class Declared
           fun <T> f() {
             class OfSuper : Kept()
             class OfClass : Declared()
             class OfFile : N()
             class OfVariable : T()
             class Qualified : T.In()
             open class Local { open inner class Nested }
             class Sub : Local() { inner class OfLocal : Nested() }
             class Faced : R { inner class NotPassed : Passed() }
             class Own<N> : N()
             class Path : Local.Nested()
             val o = object : S() { inner class InObject : Kept()\n inner class Alias : Al() }
           }
           val <T> List<T>.p: Int get() { class OfProperty : T()\n return 0 }
         }
         val <T> List<T>.q: Int get() { class OfTopProperty : T()\n return 0 }
         fun g() { object { val <T> List<T>.r: Int get() { class OfInnerProperty : T()\n return 0 } } }",
    );
    db.seal_workspace();
    let db = db.db();
    for (name, expected) in [
        ("OfSuper", "S.Kept"),
        ("OfClass", "Host.Declared"),
        ("OfFile", "N"),
        ("OfVariable", "-"),
        ("Qualified", "T.In"),
        ("OfLocal", "Local.Nested"),
        ("NotPassed", "-"),
        ("Own", "-"),
        ("Path", "Local.Nested"),
        ("InObject", "S.Kept"),
        ("Alias", "S.Kept"),
        ("OfProperty", "-"),
        ("OfTopProperty", "-"),
        ("OfInnerProperty", "-"),
    ] {
        assert_eq!(local_superclass(db, file, name), expected, "{name}");
    }
}

#[test]
fn a_kotlin_local_class_hides_a_private_classifier_of_the_superclass_around_it() {
    // The object inherits no `Base.N`, so the local class of the name is next.
    let (mut db, file) = TestDb::single_kotlin(
        "open class Base { private open class N }
         fun f() { open class N\n val o = object : Base() { inner class C : N() } }",
    );
    db.seal_workspace();
    let db = db.db();
    assert_eq!(
        resolved_superclass(db, local(db, file, "C")),
        Some(local(db, file, "N"))
    );
}

/// What `ty` names at each numbered mark `/*n*/` of the Java `source` in the
/// body of `func`, in the order of the marks.
fn at_marks<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    source: &str,
    func: FunctionLoc<'db>,
    ty: &str,
) -> Vec<String> {
    let imports = file_import_map(db, file);
    let base = vlie_hir_queries::body_base_offset(db, func);
    (1..)
        .map_while(|mark| source.find(&format!("/*{mark}*/")))
        .map(|offset| {
            let at = rowan::TextSize::from(offset as u32).checked_sub(base);
            shown(
                db,
                class_in_expression(db, &imports, func, at, &written(ty)),
            )
        })
        .collect()
}

#[test]
fn an_expression_sees_the_local_classes_declared_before_it_in_its_block() {
    let source = "class N {}
        class Host { void f() {
          /*1*/;
          { /*2*/; class N { class In {} } /*3*/; { /*4*/; } }
          /*5*/;
        } }";
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    let db = db.db();
    let func = body_of(db, file, "f");
    let local_n = local(db, file, "N");
    let imports = file_import_map(db, file);
    let named = at_marks(db, file, source, func, "N.In");
    assert_eq!(named, ["-", "-", "N.In", "N.In", "-"]);
    let base = vlie_hir_queries::body_base_offset(db, func);
    for (mark, is_local) in [(1, false), (2, false), (3, true), (4, true), (5, false)] {
        let offset = source.find(&format!("/*{mark}*/")).expect("a mark") as u32;
        let at = rowan::TextSize::from(offset) - base;
        let found = class_in_expression(db, &imports, func, Some(at), &written("N"));
        let expected = if is_local { local_n } else { class(db, "N") };
        assert_eq!(found, Some(expected), "mark {mark}");
    }
    assert_eq!(
        class_in_expression(db, &imports, func, None, &written("N")),
        Some(local_n),
        "an expression without a position sees every local class"
    );
}

#[test]
fn an_expression_searches_its_body_its_classes_and_the_file() {
    let source = "class File { static class In {} } class Base { static class Kept {} }
        class Host<V extends Base> extends Base {
          static class Member { static class In {} }
          <T extends Base> void f() {}
          void g() { class Local { void m() {} class Peer {} } }
          Object field = new Base() { void n() {} };
        }";
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    let db = db.db();
    let imports = file_import_map(db, file);
    let member = |index| {
        FunctionLoc::of_member(
            db,
            file.file_id(db),
            vlie_declaration_types::ItemLoc::top_level(2),
            index,
        )
    };
    let in_local = local_method(db, file, "Local", "m");
    let in_anonymous = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .find(|func| {
            matches!(
                func.inner_class(db),
                Some(vlie_hir_queries::InnerClass::Anonymous(_))
            )
        })
        .expect("the method of the anonymous class");
    for (func, ty, expected) in [
        (member(1), "File", "File"),
        (member(1), "File.In", "File.In"),
        (member(1), "Member", "Host.Member"),
        (member(1), "Member.In", "Host.Member.In"),
        (member(1), "Member.Missing", "-"),
        (member(1), "Kept", "Base.Kept"),
        (member(1), "Missing", "-"),
        // A type variable names no class, and selects through its bound.
        (member(1), "T", "-"),
        (member(1), "V", "-"),
        (member(1), "V.Kept", "Base.Kept"),
        (in_local, "Local", "Local"),
        (in_local, "Peer", "Local.Peer"),
        (in_local, "Member", "Host.Member"),
        (in_local, "V", "-"),
        (in_local, "File", "File"),
        (in_anonymous, "Kept", "Base.Kept"),
        (in_anonymous, "Member", "Host.Member"),
    ] {
        let found = class_in_expression(db, &imports, func, None, &written(ty));
        assert_eq!(shown(db, found), expected, "{ty}");
    }
    let array = vlie_item_tree::TypeRef::Array {
        element: Box::new(written("File")),
        nullable: vlie_type_model::Nullability::Unknown,
    };
    assert_eq!(
        class_in_expression(db, &imports, member(1), None, &array),
        None,
        "an array type is no class of the workspace"
    );
}

#[test]
fn the_scopes_of_a_body_class_are_the_classes_around_it_innermost_first() {
    let (mut db, file) = TestDb::single_java(
        "class Top { class Mid { void f() {
           class A { class B { void g() {
             Object o = new Object() { class C { void h() { class D {} } } };
           } } }
         } } }",
    );
    db.seal_workspace();
    let db = db.db();
    let scopes = |name: &str| -> Vec<String> {
        let owner = local(db, file, name);
        let (func, _) = vlie_hir_queries::declaring_body(db, owner).expect("a body class");
        body_scopes(db, func, owner)
            .into_iter()
            .map(|scope| match scope.origin(db) {
                vlie_salsa::DeclOrigin::Anonymous { .. } => "new".to_owned(),
                _ => shown(db, Some(scope)),
            })
            .collect()
    };
    assert_eq!(scopes("A"), ["Top.Mid", "Top"]);
    assert_eq!(scopes("B"), ["A", "Top.Mid", "Top"]);
    assert_eq!(scopes("C"), ["new", "A.B", "A", "Top.Mid", "Top"]);
    assert_eq!(scopes("D"), ["C", "new", "A.B", "A", "Top.Mid", "Top"]);
}
