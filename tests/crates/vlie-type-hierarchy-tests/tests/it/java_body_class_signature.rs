// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_salsa::TestDb;
use vlie_type_hierarchy::java_body_class_signature::java_body_class_signature_diagnostics;

fn slice_of(src: &str, range: TextRange) -> &str {
    let start: usize = range.start().into();
    let end: usize = range.end().into();
    src[start..end].trim()
}

fn char_at(src: &str, offset: TextSize) -> char {
    let pos: usize = offset.into();
    src[pos..].chars().next().expect("char at offset")
}

fn run_single_java(src: &str) -> Vec<Diagnostic> {
    let mut fixture = TestDb::new();
    fixture.add_java(
        "package java.lang;
         public class Object {}
         public class String {}
         public class Throwable {}
         public class Exception extends Throwable {}",
    );
    let (sf, _) = fixture.add_java(src);
    fixture.seal_workspace();
    java_body_class_signature_diagnostics(fixture.db(), sf)
}

#[test]
fn clean_local_and_anonymous_classes_produce_zero_diagnostics() {
    let mut fixture = TestDb::new();
    fixture.add_java(
        "package java.lang;
         public class Object {}
         public class String {}
         public class Exception {}",
    );
    fixture.add_java(
        "package lib;
         public class Imported {
             public static class Nested {}
         }",
    );
    fixture.add_java(
        "package starpkg;
         public class Starred {}",
    );
    let (sf, _) = fixture.add_java(
        "package p;
         import lib.Imported;
         import starpkg.*;
         class SamePkg {}
         class Outer<E> {
             static class Member {}
             <M> void run() {
                 class First {}
                 class Second<T> extends First {
                     int prim;
                     double[] primArr;
                     var inferred = 1;
                     Second<T> self;
                     T ownParam;
                     E outerParam;
                     M methodParam;
                     First sibling;
                     SamePkg samePkg;
                     Imported imported;
                     Imported.Nested nested;
                     lib.Imported.Nested qualified;
                     Starred starred;
                     Member enclosingMember;
                     String str;
                     Second(T t, var p) throws Exception {}
                     <K> K id(K k) throws Exception { return k; }
                 }
                 record LocalRec(String name, int count, E elem) {}
                 enum LocalEnum {
                     A;
                     String label;
                     E value() { return null; }
                 }
                 Object anon = new Object() {
                     String s;
                     E e;
                     M m;
                     First f;
                     <K> K echo(K k) throws Exception { return k; }
                 };
             }
         }",
    );
    let (kt_sf, _) =
        fixture.add_kotlin("package p; fun f() { class K { val x: Missing = TODO() } }");
    fixture.seal_workspace();
    let db = fixture.db();

    let java_diags = java_body_class_signature_diagnostics(db, sf);
    assert!(
        java_diags.is_empty(),
        "expected zero diagnostics for clean local/anonymous classes, got {:?}",
        java_diags
    );

    // Non-Java files always produce zero diagnostics from this pass.
    assert!(java_body_class_signature_diagnostics(db, kt_sf).is_empty());
}

#[test]
fn unresolved_simple_names_report_j06007_across_all_signature_positions() {
    let src = "package p;
         class Box<X> {}
         class Outer {
             void run() {
                 class Local<T extends MissingBound> extends MissingSuper implements MissingIface {
                     MissingField f;
                     Box<MissingArg> boxed;
                     MissingArr[] arr;
                     Local(MissingParam p) throws MissingThrows {}
                     MissingRet m() { return null; }
                 }
                 record Rec(MissingComp c) {}
                 Object anon = new Object() {
                     MissingAnon a;
                 };
             }
         }";
    let diags = run_single_java(src);

    let expected = [
        "MissingBound",
        "MissingSuper",
        "MissingIface",
        "MissingField",
        "MissingArg",
        "MissingArr",
        "MissingParam",
        "MissingThrows",
        "MissingRet",
        "MissingComp",
        "MissingAnon",
    ];
    assert_eq!(
        diags.len(),
        expected.len(),
        "diagnostics mismatch: {:?}",
        diags
    );
    for (diag, name) in diags.iter().zip(expected) {
        assert_eq!(diag.kind, DiagnosticKind::UnresolvedTypeRef);
        assert_eq!(diag.code(), "J06007");
        assert_eq!(diag.args.as_ref(), &[name]);
        assert_eq!(slice_of(src, diag.range), name);
        assert_eq!(diag.reported_at(), diag.range.start());
    }
}

#[test]
fn unresolved_qualified_package_prefix_reports_j06001_at_dot() {
    let src = "package p;
         class Outer {
             void run() {
                 class Local {
                     no.such.pkg.Thing field;
                 }
             }
         }";
    let diags = run_single_java(src);
    assert_eq!(diags.len(), 1, "got {:?}", diags);
    let d = &diags[0];
    assert_eq!(d.kind, DiagnosticKind::UnresolvedQualifierSegment);
    assert_eq!(d.code(), "J06001");
    assert_eq!(d.args.as_ref(), &["no.such.pkg"]);
    assert_eq!(slice_of(src, d.range), "no.such.pkg");
    assert_eq!(char_at(src, d.reported_at()), '.');
    let expected_dot = src.find(".Thing").expect("dot before Thing");
    assert_eq!(usize::from(d.reported_at()), expected_dot);
}

#[test]
fn valid_package_prefix_with_missing_type_reports_j06007_at_dot() {
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    fixture.add_java("package a.b; public class Present {}");
    let src = "package p;
         class Outer {
             void run() {
                 class Local {
                     a.b.Absent first;
                     java.Ghost second;
                 }
             }
         }";
    let (sf, _) = fixture.add_java(src);
    fixture.seal_workspace();
    let diags = java_body_class_signature_diagnostics(fixture.db(), sf);
    assert_eq!(diags.len(), 2, "got {:?}", diags);

    let d0 = &diags[0];
    assert_eq!(d0.kind, DiagnosticKind::UnresolvedTypeRef);
    assert_eq!(d0.code(), "J06007");
    assert_eq!(d0.args.as_ref(), &["Absent"]);
    assert_eq!(slice_of(src, d0.range), "Absent");
    assert_eq!(char_at(src, d0.reported_at()), '.');
    assert_eq!(
        usize::from(d0.reported_at()),
        src.find(".Absent").expect("dot before Absent")
    );

    let d1 = &diags[1];
    assert_eq!(d1.kind, DiagnosticKind::UnresolvedTypeRef);
    assert_eq!(d1.code(), "J06007");
    assert_eq!(d1.args.as_ref(), &["Ghost"]);
    assert_eq!(slice_of(src, d1.range), "Ghost");
    assert_eq!(char_at(src, d1.reported_at()), '.');
}

#[test]
fn missing_nested_member_on_resolved_class_reports_j06007_at_dot() {
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    fixture.add_java(
        "package lib;
         public class PkgHost {
             public static class Inner {}
         }",
    );
    let src = "package p;
         class Host {
             static class Inner {}
         }
         class Outer {
             void run() {
                 class Local {
                     Host.Inner okSimple;
                     lib.PkgHost.Inner okQualified;
                     Host.MissingOne m1;
                     Host.Inner.MissingDeep m2;
                     lib.PkgHost.MissingPkg m3;
                 }
             }
         }";
    let (sf, _) = fixture.add_java(src);
    fixture.seal_workspace();
    let diags = java_body_class_signature_diagnostics(fixture.db(), sf);
    assert_eq!(diags.len(), 3, "got {:?}", diags);

    for (diag, name, dot_needle) in [
        (&diags[0], "MissingOne", ".MissingOne"),
        (&diags[1], "MissingDeep", ".MissingDeep"),
        (&diags[2], "MissingPkg", ".MissingPkg"),
    ] {
        assert_eq!(diag.kind, DiagnosticKind::UnresolvedTypeRef);
        assert_eq!(diag.code(), "J06007");
        assert_eq!(diag.args.as_ref(), &[name]);
        assert_eq!(slice_of(src, diag.range), name);
        assert_eq!(char_at(src, diag.reported_at()), '.');
        assert_eq!(
            usize::from(diag.reported_at()),
            src.find(dot_needle).expect(dot_needle)
        );
    }
}

#[test]
fn ambiguous_inherited_member_and_star_import_report_j06003() {
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    fixture.add_java("package p1; public class Clash {}");
    fixture.add_java("package p2; public class Clash {}");
    let src = "package p;
         import p1.*;
         import p2.*;
         interface I1 { class Dup {} }
         interface I2 { class Dup {} }
         class OuterAmbig implements I1, I2 {
             void run() {
                 class InheritedFromOuter {
                     Dup fromOuter;
                 }
             }
         }
         class OuterPlain {
             void run() {
                 class InheritedByLocal implements I1, I2 {
                     Dup fromLocal;
                 }
                 class ViaClassTypeVar<T extends I1 & I2> {
                     T.Dup fromClassTv;
                 }
                 class ViaMethodTypeVar {
                     <T extends I1 & I2> T.Dup fromMethodTv() { return null; }
                     Clash fromStar;
                 }
             }
         }";
    let (sf, _) = fixture.add_java(src);
    fixture.seal_workspace();
    let diags = java_body_class_signature_diagnostics(fixture.db(), sf);
    assert_eq!(diags.len(), 5, "got {:?}", diags);

    for (idx, expected_text) in ["Dup", "Dup", "Dup", "Dup", "Clash"]
        .into_iter()
        .enumerate()
    {
        assert_eq!(diags[idx].kind, DiagnosticKind::AmbiguousReference);
        assert_eq!(diags[idx].code(), "J06003");
        assert_eq!(slice_of(src, diags[idx].range), expected_text);
    }
}

#[test]
fn type_variable_member_selection_across_scopes_chains_and_diamonds() {
    let src = "package p;
         interface Base {
             class Shared {}
         }
         interface Left extends Base {}
         interface Right extends Base {}
         class Host {
             static class Inner {
                 static class Deep {}
             }
         }
         class Outer<E extends Host> {
             static class T {}
             <M extends Host> void run() {
                 class Local<
                     C extends Host,
                     Chain extends C,
                     Diamond extends Left & Right,
                     TvBase extends Base,
                     TvLeft extends TvBase,
                     TvRight extends TvBase,
                     TvDiamond extends TvLeft & TvRight
                 > {
                     C.Inner fromLocalTp;
                     C.Inner.Deep deepFromLocalTp;
                     E.Inner fromEnclosingClassTp;
                     M.Inner fromEnclosingMethodTp;
                     Chain.Inner fromChainedClassTp;
                     Diamond.Shared fromInterfaceDiamond;
                     TvDiamond.Shared fromTvDiamond;
                     <T extends Host, U extends T, V extends T.Inner> T.Inner shadowAndSelect(
                         U.Inner u,
                         V.Deep v
                     ) {
                         return null;
                     }
                 }
             }
         }";
    let diags = run_single_java(src);
    assert!(
        diags.is_empty(),
        "expected clean type-variable member selections, got {:?}",
        diags
    );

    // Verify TvDiamond is NOT mistakenly marked opaque (seen.pop() works for diamonds):
    // selecting a missing member on TvDiamond MUST still report UnresolvedTypeRef.
    let missing_diamond_src = "package p;
         interface Base { class Shared {} }
         class Outer {
             void run() {
                 class Local<
                     TvBase extends Base,
                     TvLeft extends TvBase,
                     TvRight extends TvBase,
                     TvDiamond extends TvLeft & TvRight
                 > {
                     TvDiamond.Shared ok;
                     TvDiamond.Absent bad;
                 }
             }
         }";
    let diamond_diags = run_single_java(missing_diamond_src);
    assert_eq!(diamond_diags.len(), 1, "got {:?}", diamond_diags);
    assert_eq!(diamond_diags[0].kind, DiagnosticKind::UnresolvedTypeRef);
    assert_eq!(diamond_diags[0].args.as_ref(), &["Absent"]);
    assert_eq!(
        char_at(missing_diamond_src, diamond_diags[0].reported_at()),
        '.'
    );
}

#[test]
fn cyclic_type_variable_bounds_are_opaque_with_no_cascading_diagnostics() {
    let src = "package p;
         class Outer {
             void run() {
                 class ClassCycle<A extends B, B extends A> {
                     A.Anything f1;
                     B.Anything f2;
                 }
                 class MethodCycle {
                     <A extends B, B extends A> A.Anything m(B.Anything b) {
                         return null;
                     }
                 }
                 class SelfCycle {
                     <A extends A> A.Anything self() {
                         return null;
                     }
                 }
             }
         }";
    let diags = run_single_java(src);
    assert!(
        diags.is_empty(),
        "cyclic type-variable bounds must be opaque and emit no cascading diagnostics, got {:?}",
        diags
    );
}

#[test]
fn missing_member_on_bounded_and_unbounded_type_variables() {
    let src = "package p;
         class Host { static class Inner {} }
         class Outer {
             void run() {
                 class Local<T extends Host, U> {
                     T.MissingOnClassTp a;
                     U.MissingOnUnboundedClassTp b;
                     <M extends Host, N> M.MissingOnMethodTp m(N.MissingOnUnboundedMethodTp n) {
                         return null;
                     }
                 }
             }
         }";
    let diags = run_single_java(src);
    let expected = [
        "MissingOnClassTp",
        "MissingOnUnboundedClassTp",
        "MissingOnMethodTp",
        "MissingOnUnboundedMethodTp",
    ];
    assert_eq!(diags.len(), expected.len(), "got {:?}", diags);
    for (diag, name) in diags.iter().zip(expected) {
        assert_eq!(diag.kind, DiagnosticKind::UnresolvedTypeRef);
        assert_eq!(diag.code(), "J06007");
        assert_eq!(diag.args.as_ref(), &[name]);
        assert_eq!(slice_of(src, diag.range), name);
        assert_eq!(char_at(src, diag.reported_at()), '.');
    }

    // Without java.lang.Object in workspace, unbounded type variables become opaque.
    let mut no_obj = TestDb::new();
    let (sf, _) = no_obj.add_java(
        "package p;
         class Outer {
             void run() {
                 class Local<U> {
                     U.Missing a;
                     <N> N.Missing m() { return null; }
                 }
             }
         }",
    );
    no_obj.seal_workspace();
    assert!(java_body_class_signature_diagnostics(no_obj.db(), sf).is_empty());
}

#[test]
fn own_type_param_in_supertype_clause_is_deferred_while_enclosing_and_bounds_are_checked() {
    let src = "package p;
         class Host { static class Inner {} }
         class Outer<E extends Host> {
             void run() {
                 class OwnInSuper<T extends Host> extends T.Inner {}
                 class OwnMissingInSuper<T extends Host> extends T.Missing {}
                 class EnclosingInSuper extends E.Missing {}
                 class OwnInTypeParamBound<T extends Host, U extends T.Missing> {}
             }
         }";
    let diags = run_single_java(src);
    // OwnInSuper and OwnMissingInSuper are deferred to J09001.
    // EnclosingInSuper (E is not Local's own type param) and OwnInTypeParamBound (TypeParameterBound) report J06007.
    assert_eq!(diags.len(), 2, "got {:?}", diags);
    for diag in &diags {
        assert_eq!(diag.kind, DiagnosticKind::UnresolvedTypeRef);
        assert_eq!(diag.args.as_ref(), &["Missing"]);
        assert_eq!(char_at(src, diag.reported_at()), '.');
    }
    let first_pos = usize::from(diags[0].range.start());
    let second_pos = usize::from(diags[1].range.start());
    let enclosing_pos = src
        .find("extends E.Missing")
        .expect("EnclosingInSuper position");
    let bound_pos = src
        .find("extends T.Missing>")
        .expect("OwnInTypeParamBound position");
    assert!(first_pos > enclosing_pos && first_pos < bound_pos);
    assert!(second_pos > bound_pos);
}

#[test]
fn nested_local_in_anonymous_and_anonymous_in_local_and_field_initializer() {
    let src = "package p;
         class Host { static class Inner {} }
         class Outer<E extends Host> {
             Object fieldAnon = new Object() {
                 E.Inner okField;
                 MissingInFieldInit badField;
             };
             void run() {
                 Object outerAnon = new Object() {
                     void anonMethod() {
                         class LocalInAnon<T extends Host> {
                             T.Inner ok;
                             E.Inner okOuter;
                             MissingInLocalInAnon bad1;
                         }
                     }
                 };
                 class OuterLocal<L extends Host> {
                     void localMethod() {
                         Object anonInLocal = new Object() {
                             L.Inner okLocal;
                             E.Inner okOuter;
                             MissingInAnonInLocal bad2;
                         };
                     }
                 }
             }
         }";
    let diags = run_single_java(src);
    let mut names: Vec<&str> = diags
        .iter()
        .map(|d| {
            assert_eq!(d.kind, DiagnosticKind::UnresolvedTypeRef);
            d.args[0].as_str()
        })
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        vec![
            "MissingInAnonInLocal",
            "MissingInFieldInit",
            "MissingInLocalInAnon",
        ]
    );
}

#[test]
fn written_member_type_param_qualified_package_intersection_annotated_and_opaque_bounds() {
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    fixture.add_java(
        "package pkg;
         public class Host {
             public static class Nested {
                 public static class Deep {}
             }
         }",
    );
    let src = "package p;
         @interface Ann {}
         interface A { class FromA {} }
         interface B { class FromB {} }
         interface I1 { class Dup {} }
         interface I2 { class Dup {} }
         class Outer implements I1, I2 {
             void run() {
                 class Local {
                     <T extends pkg.Host> T.Nested okPkg() { return null; }
                     <T extends pkg.Host> T.MissingPkg badPkg() { return null; }
                     <T extends pkg.Host.Nested> T.Deep okNestedPkg() { return null; }
                     <T extends A & B> T.FromB okInter(T.FromA a) { return null; }
                     <T extends @Ann A> T.FromA okAnnotated() { return null; }
                     <T extends GhostBound> T.NoCascade opaqueUnresolved() { return null; }
                     <T extends Dup> T.NoCascadeAmbig opaqueAmbiguous() { return null; }
                 }
             }
         }";
    let (sf, _) = fixture.add_java(src);
    fixture.seal_workspace();
    let diags = java_body_class_signature_diagnostics(fixture.db(), sf);

    // Expected diagnostics:
    // 1. MissingPkg (J06007 at '.')
    // 2. GhostBound (J06007) -- NO cascading diagnostic for T.NoCascade
    // 3. Dup (J06003) -- NO cascading diagnostic for T.NoCascadeAmbig
    assert_eq!(diags.len(), 3, "got {:?}", diags);

    assert_eq!(diags[0].kind, DiagnosticKind::UnresolvedTypeRef);
    assert_eq!(diags[0].args.as_ref(), &["MissingPkg"]);
    assert_eq!(char_at(src, diags[0].reported_at()), '.');

    assert_eq!(diags[1].kind, DiagnosticKind::UnresolvedTypeRef);
    assert_eq!(diags[1].args.as_ref(), &["GhostBound"]);
    assert_eq!(slice_of(src, diags[1].range), "GhostBound");

    assert_eq!(diags[2].kind, DiagnosticKind::AmbiguousReference);
    assert_eq!(slice_of(src, diags[2].range), "Dup");
}

#[test]
fn type_variable_chained_member_missing_deep_and_written_bound_opaque_paths() {
    let src = "package p;
         import ghost.MissingImported;
         interface I1 { class Dup {} }
         interface I2 { class Dup {} }
         class Host {
             static class Inner {}
         }
         class Outer {
             void run() {
                 class Local<T extends Host, Bad extends MissingImported> {
                     T.Inner.MissingDeep deepMiss;
                     Bad.NoCascadeFromErrorImport okNoCascade;
                     <M extends I1 & I2, U extends M.Dup> U.NoCascade1 ambigMemberBound() {
                         return null;
                     }
                     <M extends Host, U extends M.Absent> U.NoCascade2 missingMemberBound() {
                         return null;
                     }
                     <W extends Host[]> W.NoCascade3 arrayBound() {
                         return null;
                     }
                 }
             }
         }";
    let diags = run_single_java(src);

    // Expected:
    // 1. MissingImported on `Bad extends MissingImported` (J06007) — NO cascade on Bad.NoCascadeFromErrorImport
    // 2. MissingDeep on `T.Inner.MissingDeep` (J06007 at the second '.')
    // 3. Dup on `U extends M.Dup` (J06003) — NO cascade on U.NoCascade1
    // 4. Absent on `U extends M.Absent` (J06007 at '.') — NO cascade on U.NoCascade2
    // 5. NO cascade on W.NoCascade3 (non-named array bound -> opaque)
    assert_eq!(diags.len(), 4, "got {:?}", diags);

    assert_eq!(diags[0].kind, DiagnosticKind::UnresolvedTypeRef);
    assert_eq!(diags[0].args.as_ref(), &["MissingImported"]);

    assert_eq!(diags[1].kind, DiagnosticKind::UnresolvedTypeRef);
    assert_eq!(diags[1].args.as_ref(), &["MissingDeep"]);
    assert_eq!(char_at(src, diags[1].reported_at()), '.');
    assert_eq!(
        usize::from(diags[1].reported_at()),
        src.find(".MissingDeep").expect("dot before MissingDeep")
    );

    assert_eq!(diags[2].kind, DiagnosticKind::AmbiguousReference);
    assert_eq!(slice_of(src, diags[2].range), "Dup");

    assert_eq!(diags[3].kind, DiagnosticKind::UnresolvedTypeRef);
    assert_eq!(diags[3].args.as_ref(), &["Absent"]);
    assert_eq!(char_at(src, diags[3].reported_at()), '.');
}

#[test]
fn body_class_own_and_inherited_member_types_and_qualified_var() {
    let src = "package p;
         class Base {
             static class Inherited {}
         }
         class Outer {
             void run() {
                 class WithOwnMember {
                     class Own {}
                     Own ownField;
                     WithOwnMember.Own qualifiedOwn;
                     var.Inner qualifiedVar;
                 }
                 Base anon = new Base() {
                     Inherited okInherited;
                     MissingOnAnon missing;
                 };
             }
         }";
    let diags = run_single_java(src);
    assert_eq!(diags.len(), 2, "got {:?}", diags);

    assert_eq!(diags[0].kind, DiagnosticKind::UnresolvedTypeRef);
    assert_eq!(diags[0].code(), "J06007");
    assert_eq!(diags[0].args.as_ref(), &["Inner"]);
    assert_eq!(slice_of(src, diags[0].range), "Inner");

    assert_eq!(diags[1].kind, DiagnosticKind::UnresolvedTypeRef);
    assert_eq!(diags[1].code(), "J06007");
    assert_eq!(diags[1].args.as_ref(), &["MissingOnAnon"]);
}
