// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Direct public-API and end-to-end tests for Java switch exhaustiveness
//! (`vlie_cfg_queries::exhaustiveness::java`, `flow_diagnostics`, and
//! `file_flow_diagnostics`).

use std::collections::BTreeMap;

use vlie_cfg_queries::exhaustiveness::java::{Cell, Column, Coverage, CoverageBudget, Matrix};
use vlie_cfg_queries::{file_flow_diagnostics, flow_diagnostics};
use vlie_core::{Language, TargetVersions};
use vlie_declaration_resolution::import_map::file_import_map;
use vlie_diagnostics::DiagnosticKind;
use vlie_gold::hir::collect_java_functions;
use vlie_hir_queries::{
    Body, BodyWithSourceMap, Expr, InferenceResult, MatchArm, Pat, TypeRefSource,
};
use vlie_salsa::{DeclOrigin, FqName, LanguageVersions, SourceFile, TestDb, TypeId};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

const EXPR_DIAG: &[DiagnosticKind] = &[DiagnosticKind::NonExhaustiveSwitchExpression];

const JAVA_LANG_STUBS: &str = r#"
package java.lang;
public class Object {}
public abstract class Enum<E extends Enum<E>> {}
public abstract class Record {}
public interface Comparable<T> {}
public final class String implements Comparable<String> {
    public int length() { return 0; }
    public boolean isEmpty() { return false; }
}
public final class Boolean implements Comparable<Boolean> {}
public final class Integer implements Comparable<Integer> {}
public final class Byte implements Comparable<Byte> {}
public final class Short implements Comparable<Short> {}
public final class Character implements Comparable<Character> {}
public final class Long implements Comparable<Long> {}
public final class Float implements Comparable<Float> {}
public final class Double implements Comparable<Double> {}
"#;

fn make_java_db(source: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    db.add_file_at("java/lang/Stubs.java", JAVA_LANG_STUBS, Language::Java);
    let (file, _) = db.add_file_at("T.java", source, Language::Java);
    db.seal_workspace();
    if source.starts_with("//! preview: true") {
        let lv = LanguageVersions::new(
            db.db(),
            BTreeMap::new(),
            TargetVersions {
                java_preview: true,
                ..TargetVersions::default()
            },
        );
        db.db_mut().set_language_versions(lv);
    }
    (db, file)
}

/// Lower method `.f` in `source` and pass its `Coverage`, body, inference
/// result, and database to `test`.
fn with_method(
    source: &str,
    test: impl for<'db> FnOnce(
        &Coverage<'_, 'db>,
        &BodyWithSourceMap<'db>,
        &InferenceResult<'db>,
        &'db TestDb,
    ),
) {
    let (test_db, file) = make_java_db(source);
    let db = test_db.db();
    let funcs = collect_java_functions(&test_db, file);
    let (_, func) = funcs
        .iter()
        .find(|(label, _)| label.ends_with(".f"))
        .unwrap_or_else(|| panic!("method `.f` not found"));
    let body = vlie_hir_queries::function_body(db, *func);
    let infer = vlie_inference_bodies::inference(db, *func);
    let fim = file_import_map(db, file);
    let coverage = Coverage::with_body(db, *func, &fim, &body, &infer, file.file_id(db));
    test(&coverage, &body, &infer, &test_db);
}

/// Lower method `.f` in `source` and locate its first `Expr::Match`.
fn with_switch(
    source: &str,
    test: impl for<'db> FnOnce(&Coverage<'_, 'db>, Type<'db>, &[MatchArm<'db>], &'db TestDb),
) {
    with_method(source, |coverage, body, infer, test_db| {
        let (selector, arms) = body
            .body
            .exprs
            .iter()
            .find_map(|(_, expr)| match expr {
                Expr::Match {
                    scrutinee, arms, ..
                } => Some((*scrutinee, arms.as_ref())),
                _ => None,
            })
            .expect("expected a switch in `.f`");
        let selector_ty = infer.expr_types.get(selector).expect("selector type");
        test(coverage, selector_ty, arms, test_db);
    });
}

fn call_arg_type<'db>(body: &Body<'db>, infer: &InferenceResult<'db>, callee: &str) -> Type<'db> {
    let arg = body
        .exprs
        .iter()
        .find_map(|(_, expr)| match expr {
            Expr::Call {
                method_name, args, ..
            } if method_name.as_str() == callee => args.first().copied(),
            _ => None,
        })
        .unwrap_or_else(|| panic!("call `{callee}(...)` not found"));
    infer
        .expr_types
        .get(arg)
        .unwrap_or_else(|| panic!("argument of `{callee}` has no inferred type"))
}

fn check_matrix<'db>(
    coverage: &Coverage<'_, 'db>,
    columns: Vec<Column<'db>>,
    rows: Vec<Vec<Cell<'db>>>,
) -> Option<bool> {
    coverage.covers_matrix(Matrix { columns, rows }, &mut CoverageBudget::new())
}

fn is_switch_exhaustiveness(kind: DiagnosticKind) -> bool {
    matches!(
        kind,
        DiagnosticKind::NonExhaustiveSwitchExpression
            | DiagnosticKind::NonExhaustiveSwitchStatement
    )
}

fn file_exhaustiveness(test_db: &TestDb, file: SourceFile) -> Vec<DiagnosticKind> {
    let db = test_db.db();
    let mut diags: Vec<_> = file_flow_diagnostics(db, file)
        .iter()
        .filter(|d| is_switch_exhaustiveness(d.kind))
        .map(|d| (d.range.start(), d.kind))
        .collect();
    diags.sort_by_key(|(start, _)| *start);
    diags.into_iter().map(|(_, kind)| kind).collect()
}

/// Verify that every whitespace-separated method in `exhaustive` reports no
/// switch-exhaustiveness diagnostic and every method in `non_exhaustive`
/// reports `[expected]`.
fn check_methods(source: &str, exhaustive: &str, non_exhaustive: &str, expected: DiagnosticKind) {
    let (test_db, file) = make_java_db(source);
    let db = test_db.db();
    let funcs = collect_java_functions(&test_db, file);
    let check_one = |name: &str, want: &[DiagnosticKind]| {
        let suffix = format!(".{name}");
        let (_, func) = funcs
            .iter()
            .find(|(label, _)| label.ends_with(&suffix))
            .unwrap_or_else(|| panic!("method `{name}` not found"));
        let mut actual: Vec<_> = flow_diagnostics(db, *func)
            .iter()
            .filter(|d| is_switch_exhaustiveness(d.kind))
            .map(|d| (d.range.start(), d.kind))
            .collect();
        actual.sort_by_key(|(start, _)| *start);
        let actual: Vec<_> = actual.into_iter().map(|(_, k)| k).collect();
        assert_eq!(actual.as_slice(), want, "method `{name}`");
    };
    for name in exhaustive.split_whitespace() {
        check_one(name, &[]);
    }
    for name in non_exhaustive.split_whitespace() {
        check_one(name, &[expected]);
    }
}

// ── Direct Coverage / Matrix / Column / Cell / CoverageBudget API tests ────

#[test]
fn coverage_budget_default_direct_exhaustion_and_reuse() {
    with_method("class T { void f() {} }", |coverage, _, _, test_db| {
        let db = test_db.db();
        let mut budget = CoverageBudget::default();
        assert!(!budget.exhausted());

        let int_ty = Type::new_primitive(db, PrimitiveType::Int);
        // 1 column with 100_000 rows charges 100_000 * 2 + 1 + 1 > 100_000.
        let oversized = Matrix {
            columns: vec![Column::new(int_ty)],
            rows: vec![vec![Cell::Any]; 100_000],
        };
        assert_eq!(coverage.covers_matrix(oversized, &mut budget), None);
        assert!(budget.exhausted());

        // Reusing an exhausted budget fails immediately even on an empty matrix.
        let empty = Matrix {
            columns: Vec::new(),
            rows: Vec::new(),
        };
        assert_eq!(coverage.covers_matrix(empty, &mut budget), None);
        assert!(budget.exhausted());
    });
}

#[test]
fn covers_matrix_empty_zero_column_error_and_malformed_shapes() {
    let source = "sealed interface Broken permits Missing {}\n\
                  class T { void useBroken(Broken b) {} void f(Broken b) { useBroken(b); } }";
    with_method(source, |coverage, body, infer, test_db| {
        let db = test_db.db();
        let int_ty = Type::new_primitive(db, PrimitiveType::Int);
        let err_ty = Type::new_error(db);
        let broken_ty = call_arg_type(&body.body, infer, "useBroken");

        // 0 columns with 0 rows -> uncovered (`Some(false)`), budget stays live.
        let mut budget = CoverageBudget::new();
        assert_eq!(
            coverage.covers_matrix(
                Matrix {
                    columns: vec![],
                    rows: vec![]
                },
                &mut budget
            ),
            Some(false)
        );
        assert!(!budget.exhausted());

        // 0-column vacuous total row vs malformed row; 1-column empty rows for known,
        // error, and incomplete sealed; total `Cell::Any` short-circuiting `Error`.
        let cases = [
            (vec![], vec![vec![]], Some(true)),
            (vec![], vec![vec![Cell::Type(int_ty)]], None),
            (vec![Column::new(int_ty)], vec![], Some(false)),
            (vec![Column::new(err_ty)], vec![], None),
            (vec![Column::new(broken_ty)], vec![], None),
            (vec![Column::new(err_ty)], vec![vec![Cell::Any]], Some(true)),
        ];
        for (cols, rows, expected) in cases {
            assert_eq!(check_matrix(coverage, cols, rows), expected);
        }
    });
}

#[test]
fn covers_matrix_multi_column_any_drop_type_promotion_and_product_gaps() {
    let source = "sealed interface S permits A, B {} final class A implements S {} final class B implements S {}\n\
                  class T { void pS(S s) {} void pA(A a) {} void pB(B b) {} void f(S s, A a, B b) { pS(s); pA(a); pB(b); } }";
    with_method(source, |coverage, body, infer, _| {
        let s = call_arg_type(&body.body, infer, "pS");
        let a = call_arg_type(&body.body, infer, "pA");
        let b = call_arg_type(&body.body, infer, "pB");
        let (ca, cb) = (Cell::Type(a), Cell::Type(b));
        let cols = |x, y| vec![Column::new(x), Column::new(y)];

        // Pre-`type_covers` all-`Any` column drop; post-`type_covers` promotion drop;
        // diagonal product gap; complete 2x2 product (also exercising residual state dedup).
        assert_eq!(
            check_matrix(
                coverage,
                cols(s, a),
                vec![vec![ca, Cell::Any], vec![cb, Cell::Any]]
            ),
            Some(true)
        );
        assert_eq!(
            check_matrix(coverage, cols(s, a), vec![vec![ca, ca], vec![cb, ca]]),
            Some(true)
        );
        assert_eq!(
            check_matrix(coverage, cols(s, s), vec![vec![ca, ca], vec![cb, cb]]),
            Some(false)
        );
        assert_eq!(
            check_matrix(
                coverage,
                cols(s, s),
                vec![vec![ca, ca], vec![ca, cb], vec![cb, ca], vec![cb, cb]],
            ),
            Some(true)
        );
    });
}

#[test]
fn covers_matrix_invalid_and_mismatched_record_cells() {
    let source = r#"
record Point(int x, int y) {}
record Other(int z) {}
class T {
    int f(Object o) {
        return switch (o) {
            case Point pt -> 1;
            case Other(int z) -> z;
            default -> 0;
        };
    }
}
"#;
    with_method(source, |coverage, body, infer, _| {
        let type_test_pat = body
            .body
            .pats
            .iter()
            .find_map(|(id, pat)| matches!(pat, Pat::TypeTest { .. }).then_some(id))
            .expect("Point type-test pattern");
        let point_ty = infer
            .type_ref_resolution(&TypeRefSource::Pattern { pat: type_test_pat })
            .expect("Point pattern type");
        let wild_pat = body
            .body
            .pats
            .iter()
            .find_map(|(id, pat)| matches!(pat, Pat::Wild).then_some(id))
            .expect("default wild pattern");
        let other_destructure_pat = body
            .body
            .pats
            .iter()
            .find_map(|(id, pat)| matches!(pat, Pat::Destructure { .. }).then_some(id))
            .expect("Other destructure pattern");

        // `Pat::TypeTest` of matching class hits the `Pat::Destructure` guard (`None`);
        // `Pat::Wild` has no pattern type (`None`); `Other(...)` skips non-matching record (`Some(false)`).
        for (pat, expected) in [
            (type_test_pat, None),
            (wild_pat, None),
            (other_destructure_pat, Some(false)),
        ] {
            assert_eq!(
                check_matrix(
                    coverage,
                    vec![Column::new(point_ty)],
                    vec![vec![Cell::Record(pat)]]
                ),
                expected
            );
        }
    });
}

#[test]
fn column_type_handles_primitives_arrays_nominals_type_params_intersections_and_errors() {
    let source = r#"
interface I1 {} interface I2 {}
sealed interface S permits A {} final class A implements S {}
enum E { X } record R(int n) {}
class T {
    void pInt(int x) {} void pArr(int[] x) {} void pObj(Object x) {}
    void pEnum(E x) {} void pSealed(S x) {} void pRec(R x) {}
    void pI1(I1 x) {} void pI2(I2 x) {}
    <X> void pUnbounded(X x) {} <X extends S> void pBounded(X x) {} <X extends I1 & I2> void pMulti(X x) {}
    <U, V extends S, W extends I1 & I2> void f(
        int i, int[] arr, Object obj, E e, S s, R r, I1 i1, I2 i2, U u, V v, W w
    ) {
        pInt(i); pArr(arr); pObj(obj); pEnum(e); pSealed(s); pRec(r);
        pI1(i1); pI2(i2); pUnbounded(u); pBounded(v); pMulti(w);
    }
}
"#;
    with_method(source, |coverage, body, infer, test_db| {
        let db = test_db.db();
        let arg = |name| call_arg_type(&body.body, infer, name);
        let (obj_ty, sealed_ty) = (arg("pObj"), arg("pSealed"));
        for callee in ["pInt", "pArr", "pObj", "pEnum", "pSealed", "pRec"] {
            let ty = arg(callee);
            assert_eq!(coverage.column_type(ty), Some(ty), "{callee}");
        }
        // Unbounded `<U>` erases to `Object`; single-bounded `<V extends S>` unwraps to `S`.
        let erased_u = coverage.column_type(arg("pUnbounded")).expect("erased <U>");
        assert_eq!(coverage.class_id(erased_u), coverage.class_id(obj_ty));
        let unwrapped_v = coverage
            .column_type(arg("pBounded"))
            .expect("unwrapped <V>");
        assert_eq!(coverage.class_id(unwrapped_v), coverage.class_id(sealed_ty));

        // Multi-bounded `<W extends I1 & I2>`, explicit intersections, `Error`, and unresolved
        // nominal types all return `None`.
        assert_eq!(coverage.column_type(arg("pMulti")), None);
        let inter = Type::new(
            db,
            TypeKind::Intersection(Box::new([arg("pI1"), arg("pI2")])),
            Nullability::NotNull,
        );
        assert_eq!(coverage.column_type(inter), None);
        assert_eq!(coverage.column_type(Type::new_error(db)), None);
        let unresolved = Type::new(
            db,
            TypeKind::Applied {
                base: TypeId::new(
                    db,
                    DeclOrigin::Error,
                    FqName::from_segments("", &["NoSuch"]),
                ),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        assert_eq!(coverage.column_type(unresolved), None);
    });
}

#[test]
fn pattern_rows_handles_default_null_guards_enums_and_unresolved_labels() {
    let null_default = "enum E { A, B } class T { int f(E e) { return switch (e) { case A -> 1; case null, default -> 2; }; } }";
    with_switch(null_default, |coverage, selector, arms, _| {
        assert_eq!(
            coverage.pattern_rows(selector, arms),
            Some(vec![vec![Cell::Any]])
        );
    });

    // `null` and restricting guards are skipped; constant `when true` and unguarded arms remain.
    let mixed = r#"
sealed interface S permits A, B {}
final class A implements S {}
final class B implements S {}
class T {
    int f(S s, boolean flag) {
        return switch (s) {
            case null -> 0; case A a when flag -> 1; case A a when false -> 2;
            case A a when true -> 3; case B b -> 4;
        };
    }
}
"#;
    with_switch(mixed, |coverage, selector, arms, _| {
        assert_eq!(
            coverage.pattern_rows(selector, arms).expect("rows").len(),
            2
        );
        assert_eq!(coverage.covers(selector, arms), Some(true));
    });

    let partial = "enum E { A, B } class T { int f(E e) { return switch (e) { case null -> 0; case A -> 1; }; } }";
    with_switch(partial, |coverage, selector, arms, _| {
        assert_eq!(coverage.pattern_rows(selector, arms), Some(Vec::new()));
        assert_eq!(coverage.covers(selector, arms), Some(false));
    });

    let unresolved = "enum E { A, B } class T { int f(E e) { return switch (e) { case A -> 1; case MISSING -> 2; }; } }";
    with_switch(unresolved, |coverage, selector, arms, _| {
        assert_eq!(coverage.pattern_rows(selector, arms), None);
        assert_eq!(coverage.covers(selector, arms), None);
    });
}

#[test]
fn sealed_leaves_handles_abstract_concrete_transitive_enum_non_sealed_and_incomplete() {
    let source = r#"
interface Plain {} enum E { X, Y }
sealed class Concrete permits ConcreteSub {} final class ConcreteSub extends Concrete {}
abstract sealed class Root permits Mid, Leaf1 {} sealed interface Mid permits Leaf2, Leaf3 {}
final class Leaf1 extends Root {} final class Leaf2 extends Root implements Mid {} final class Leaf3 implements Mid {}
sealed interface WithConcreteMid permits ConcreteMid {}
sealed class ConcreteMid implements WithConcreteMid permits UnderMid {} final class UnderMid extends ConcreteMid {}
sealed interface Mixed permits MixedEnum, Open {} enum MixedEnum implements Mixed { ONE } non-sealed class Open implements Mixed {}
sealed interface Incomplete permits Known, Unknown {} final class Known implements Incomplete {}
class T {
    void pInt(int x) {} void pArr(int[] x) {} void pPlain(Plain x) {}
    void pEnum(E x) {} void pConcrete(Concrete x) {} void pRoot(Root x) {}
    void pConcreteMid(WithConcreteMid x) {} void pMixed(Mixed x) {} void pIncomplete(Incomplete x) {}
    void f(int i, int[] a, Plain p, E e, Concrete c, Root r, WithConcreteMid w, Mixed m, Incomplete inc) {
        pInt(i); pArr(a); pPlain(p); pEnum(e); pConcrete(c); pRoot(r); pConcreteMid(w); pMixed(m); pIncomplete(inc);
    }
}
"#;
    with_method(source, |coverage, body, infer, test_db| {
        let db = test_db.db();
        let leaf_names = |callee: &str| {
            let ty = call_arg_type(&body.body, infer, callee);
            coverage
                .sealed_leaves(ty, &mut CoverageBudget::new())
                .map(|opt| {
                    opt.map(|tys| {
                        let mut names: Vec<_> = tys
                            .into_iter()
                            .map(|t| {
                                coverage
                                    .class_id(t)
                                    .unwrap()
                                    .fqn(db)
                                    .class_path
                                    .last()
                                    .unwrap()
                                    .as_str()
                                    .to_string()
                            })
                            .collect();
                        names.sort();
                        names
                    })
                })
        };

        for non_splittable in ["pInt", "pArr", "pPlain", "pEnum", "pConcrete"] {
            assert_eq!(leaf_names(non_splittable), Some(None), "{non_splittable}");
        }
        assert_eq!(
            leaf_names("pRoot"),
            Some(Some(vec!["Leaf1".into(), "Leaf2".into(), "Leaf3".into()]))
        );
        assert_eq!(
            leaf_names("pConcreteMid"),
            Some(Some(vec!["ConcreteMid".into()]))
        );
        assert_eq!(
            leaf_names("pMixed"),
            Some(Some(vec!["MixedEnum".into(), "Open".into()]))
        );
        assert_eq!(leaf_names("pIncomplete"), None);
    });
}

#[test]
fn covers_rejects_error_and_non_preview_boolean_and_accepts_preview_primitives() {
    let no_preview =
        "class T { int f(boolean b) { return switch (b) { case true -> 1; case false -> 2; }; } }";
    with_switch(no_preview, |coverage, selector, arms, test_db| {
        assert_eq!(coverage.covers(Type::new_error(test_db.db()), arms), None);
        assert_eq!(coverage.covers(selector, arms), None);
    });

    let preview_full = "//! preview: true\nclass T { int f(boolean b) { return switch (b) { case true -> 1; case false -> 2; }; } }";
    with_switch(preview_full, |coverage, selector, arms, _| {
        assert_eq!(
            coverage.pattern_rows(selector, arms),
            Some(vec![vec![Cell::Any]])
        );
        assert_eq!(coverage.covers(selector, arms), Some(true));
    });

    let preview_partial = "//! preview: true\nclass T { int f(boolean b) { return switch (b) { case true -> 1; }; } }";
    with_switch(preview_partial, |coverage, selector, arms, _| {
        assert_eq!(coverage.covers(selector, arms), Some(false));
    });

    let preview_long = "//! preview: true\nclass T { int f(long n) { return switch (n) { case 1L -> 1; case long x -> (int) x; }; } }";
    with_switch(preview_long, |coverage, selector, arms, _| {
        assert_eq!(coverage.covers(selector, arms), Some(true));
    });
}

// ── End-to-end Java switch exhaustiveness via flow_diagnostics ─────────────

#[test]
fn enum_switch_expressions_complete_missing_default_null_default_duplicates_and_groups() {
    let source = r#"
enum Color { RED, GREEN, BLUE }
enum Empty {}
class T {
    int complete(Color c) { return switch (c) { case RED -> 1; case GREEN -> 2; case BLUE -> 3; }; }
    int missing(Color c) { return switch (c) { case RED -> 1; case GREEN -> 2; }; }
    int withDefault(Color c) { return switch (c) { case RED -> 1; default -> 0; }; }
    int withNullDefault(Color c) { return switch (c) { case RED -> 1; case null, default -> 0; }; }
    int withNullOnly(Color c) { return switch (c) { case null -> 0; case RED -> 1; case GREEN -> 2; }; }
    int duplicateMissing(Color c) { return switch (c) { case RED -> 1; case RED -> 2; case GREEN -> 3; }; }
    int duplicateComplete(Color c) { return switch (c) { case RED -> 1; case RED -> 2; case GREEN -> 3; case BLUE -> 4; }; }
    int emptyNoDefault(Empty e) { return switch (e) { case null -> 0; }; }
    int emptyWithDefault(Empty e) { return switch (e) { default -> 0; }; }
    int colonGroupMissing(Color c) { return switch (c) { case RED: yield 1; case GREEN: yield 2; }; }
    int colonGroupComplete(Color c) { return switch (c) { case RED: yield 1; case GREEN: yield 2; case BLUE: yield 3; }; }
}
"#;
    check_methods(
        source,
        "complete withDefault withNullDefault duplicateComplete emptyWithDefault colonGroupComplete",
        "missing withNullOnly duplicateMissing emptyNoDefault colonGroupMissing",
        DiagnosticKind::NonExhaustiveSwitchExpression,
    );
}

#[test]
fn sealed_hierarchies_direct_transitive_non_sealed_generic_and_implicit_permits() {
    let source = r#"
sealed interface Direct permits D1, D2 {} final class D1 implements Direct {} final class D2 implements Direct {}
sealed interface Root permits Mid, RLeaf {} sealed interface Mid permits MLeaf1, MLeaf2 {}
final class RLeaf implements Root {} final class MLeaf1 implements Mid {} final class MLeaf2 implements Mid {}
sealed interface OpenRoot permits OpenMid, ClosedLeaf {}
non-sealed class OpenMid implements OpenRoot {} final class SubOfOpen extends OpenMid {} final class ClosedLeaf implements OpenRoot {}
abstract sealed class ImplicitSealed {} final class ImpA extends ImplicitSealed {} final class ImpB extends ImplicitSealed {}
sealed class ConcreteSealed permits ConcreteChild {} final class ConcreteChild extends ConcreteSealed {}
sealed interface WithEnum permits KindEnum, KindClass {} enum KindEnum implements WithEnum { K1, K2 } final class KindClass implements WithEnum {}
sealed interface Boxed<T> permits StrBox, IntBox {} final class StrBox implements Boxed<String> {} final class IntBox implements Boxed<Integer> {}
class T {
    int directOk(Direct d) { return switch (d) { case D1 x -> 1; case D2 x -> 2; }; }
    int directMissing(Direct d) { return switch (d) { case D1 x -> 1; }; }
    int transitiveLeaves(Root r) { return switch (r) { case MLeaf1 x -> 1; case MLeaf2 x -> 2; case RLeaf x -> 3; }; }
    int transitiveViaMid(Root r) { return switch (r) { case Mid x -> 1; case RLeaf x -> 2; }; }
    int transitiveMissing(Root r) { return switch (r) { case MLeaf1 x -> 1; case RLeaf x -> 2; }; }
    int nonSealedOk(OpenRoot r) { return switch (r) { case OpenMid x -> 1; case ClosedLeaf x -> 2; }; }
    int nonSealedSubOnly(OpenRoot r) { return switch (r) { case SubOfOpen x -> 1; case ClosedLeaf x -> 2; }; }
    int implicitOk(ImplicitSealed s) { return switch (s) { case ImpA x -> 1; case ImpB x -> 2; }; }
    int implicitMissing(ImplicitSealed s) { return switch (s) { case ImpA x -> 1; }; }
    int concreteChildOnly(ConcreteSealed c) { return switch (c) { case ConcreteChild x -> 1; }; }
    int concreteSelf(ConcreteSealed c) { return switch (c) { case ConcreteSealed x -> 1; }; }
    int withEnumOk(WithEnum w) { return switch (w) { case KindEnum.K1 -> 1; case KindEnum.K2 -> 2; case KindClass x -> 3; }; }
    int withEnumMissing(WithEnum w) { return switch (w) { case KindEnum.K1 -> 1; case KindClass x -> 3; }; }
    int genericApplicableOnly(Boxed<String> b) { return switch (b) { case StrBox x -> 1; }; }
}
"#;
    check_methods(
        source,
        "directOk transitiveLeaves transitiveViaMid nonSealedOk implicitOk concreteSelf withEnumOk genericApplicableOnly",
        "directMissing transitiveMissing nonSealedSubOnly implicitMissing concreteChildOnly withEnumMissing",
        DiagnosticKind::NonExhaustiveSwitchExpression,
    );
}

#[test]
fn record_deconstruction_patterns_nested_sealed_unnamed_and_guarded() {
    let source = r#"
sealed interface S permits A, B {} final class A implements S {} final class B implements S {}
record Pair(S first, S second) {} record Inner(S value) {} record Outer(Inner inner, S tail) {} record Holder<T>(T value) {}
class T {
    int pairAllFour(Pair p) {
        return switch (p) { case Pair(A _, A _) -> 1; case Pair(A _, B _) -> 2; case Pair(B _, A _) -> 3; case Pair(B _, B _) -> 4; };
    }
    int pairDiagonalOnly(Pair p) { return switch (p) { case Pair(A _, A _) -> 1; case Pair(B _, B _) -> 2; }; }
    int pairUnnamedComplete(Pair p) { return switch (p) { case Pair(A _, _) -> 1; case Pair(B _, _) -> 2; }; }
    int pairUnnamedMissing(Pair p) { return switch (p) { case Pair(A _, A _) -> 1; case Pair(B _, _) -> 2; }; }
    int nestedComplete(Outer o) {
        return switch (o) { case Outer(Inner(A _), A _) -> 1; case Outer(Inner(A _), B _) -> 2; case Outer(Inner(B _), _) -> 3; };
    }
    int nestedMissing(Outer o) { return switch (o) { case Outer(Inner(A _), A _) -> 1; case Outer(Inner(B _), _) -> 2; }; }
    int genericHolderComplete(Holder<S> h) { return switch (h) { case Holder(A a) -> 1; case Holder(B b) -> 2; }; }
    int genericHolderMissing(Holder<S> h) { return switch (h) { case Holder(A a) -> 1; }; }
    int genericHolderVar(Holder<S> h) { return switch (h) { case Holder(var x) -> 1; }; }
    int guardedNoFallback(Pair p, boolean flag) { return switch (p) { case Pair(A _, _) when flag -> 1; case Pair(B _, _) -> 2; }; }
    int guardedWithFallback(Pair p, boolean flag) {
        return switch (p) { case Pair(A _, _) when flag -> 1; case Pair(A _, _) -> 2; case Pair(B _, _) -> 3; };
    }
    int constTrueGuard(S s) { return switch (s) { case A a when true -> 1; case B b -> 2; }; }
    int constFalseGuard(S s) { return switch (s) { case A a when false -> 1; case B b -> 2; }; }
}
"#;
    check_methods(
        source,
        "pairAllFour pairUnnamedComplete nestedComplete genericHolderComplete genericHolderVar guardedWithFallback constTrueGuard",
        "pairDiagonalOnly pairUnnamedMissing nestedMissing genericHolderMissing guardedNoFallback constFalseGuard",
        DiagnosticKind::NonExhaustiveSwitchExpression,
    );
}

#[test]
fn primitive_string_boolean_object_and_array_switch_expressions() {
    let source = r#"//! preview: true
class T {
    int intMissing(int n) { return switch (n) { case 0 -> 1; case 1 -> 2; }; }
    int intDefault(int n) { return switch (n) { case 0 -> 1; default -> 2; }; }
    int stringMissing(String s) { return switch (s) { case "a" -> 1; case "b" -> 2; }; }
    int stringTypePat(String s) { return switch (s) { case "a" -> 1; case String x -> x.length(); }; }
    int boolComplete(boolean b) { return switch (b) { case true -> 1; case false -> 0; }; }
    int boolMissing(boolean b) { return switch (b) { case true -> 1; }; }
    int boolPattern(boolean b) { return switch (b) { case boolean x -> x ? 1 : 0; }; }
    int objectMissing(Object o) { return switch (o) { case String s -> 1; case Integer i -> 2; }; }
    int objectTotal(Object o) { return switch (o) { case String s -> 1; case Object x -> 2; }; }
    int arrayMissing(int[] arr) { return switch (arr) { case null -> 0; }; }
    int arrayObject(int[] arr) { return switch (arr) { case Object o -> 1; }; }
}
"#;
    check_methods(
        source,
        "intDefault stringTypePat boolComplete boolPattern objectTotal arrayObject",
        "intMissing stringMissing boolMissing objectMissing arrayMissing",
        DiagnosticKind::NonExhaustiveSwitchExpression,
    );
}

#[test]
fn switch_statements_legacy_vs_enhanced_and_malformed_body_gate() {
    let source = r#"//! preview: true
enum E { A, B }
sealed interface S permits X, Y {}
final class X implements S {}
final class Y implements S {}
class T {
    void legacyInt(int n) { switch (n) { case 1 -> {} } }
    void legacyString(String s) { switch (s) { case "a" -> {} } }
    void legacyEnum(E e) { switch (e) { case A -> {} } }
    void enumNullMissing(E e) { switch (e) { case null -> {} case A -> {} } }
    void enumNullComplete(E e) { switch (e) { case null -> {} case A -> {} case B -> {} } }
    void stringPatternMissing(String s) { switch (s) { case String x when !x.isEmpty() -> {} } }
    void objectStmtMissing(Object o) { switch (o) { case String s -> {} } }
    void objectStmtComplete(Object o) { switch (o) { case String s -> {} case Object x -> {} } }
    void sealedStmtMissing(S s) { switch (s) { case X x -> {} } }
    void sealedStmtComplete(S s) { switch (s) { case X x -> {} case Y y -> {} } }
    void boolStmtMissing(boolean b) { switch (b) { case true -> {} } }
    void boolStmtComplete(boolean b) { switch (b) { case true -> {} case false -> {} } }
}
"#;
    check_methods(
        source,
        "legacyInt legacyString legacyEnum enumNullComplete objectStmtComplete sealedStmtComplete boolStmtComplete",
        "enumNullMissing stringPatternMissing objectStmtMissing sealedStmtMissing boolStmtMissing",
        DiagnosticKind::NonExhaustiveSwitchStatement,
    );

    let broken = "enum E { A, B } class T { int f(E e) { int bad = ; return switch (e) { case A -> 1; }; } }";
    let (broken_db, broken_file) = make_java_db(broken);
    assert_eq!(file_exhaustiveness(&broken_db, broken_file), []);
}

#[test]
fn incremental_edits_adding_enum_constant_or_sealed_subtype_flip_exhaustiveness() {
    let enum_v1 = "enum Color { RED, GREEN }\n\
                   class T { int f(Color c) { return switch (c) { case RED -> 1; case GREEN -> 2; }; } }\n";
    let enum_v2 = "enum Color { RED, GREEN, BLUE }\n\
                   class T { int f(Color c) { return switch (c) { case RED -> 1; case GREEN -> 2; }; } }\n";
    let enum_v3 = "enum Color { RED, GREEN, BLUE }\n\
                   class T { int f(Color c) { return switch (c) { case RED -> 1; case GREEN -> 2; case BLUE -> 3; }; } }\n";
    let (mut enum_db, enum_file) = make_java_db(enum_v1);
    assert_eq!(file_exhaustiveness(&enum_db, enum_file), []);
    enum_db.set_file_text(enum_file, enum_v2);
    assert_eq!(file_exhaustiveness(&enum_db, enum_file), EXPR_DIAG);
    enum_db.set_file_text(enum_file, enum_v3);
    assert_eq!(file_exhaustiveness(&enum_db, enum_file), []);

    let sealed_v1 = "\
sealed interface Shape permits Circle, Rect {}
final class Circle implements Shape {}
final class Rect implements Shape {}
class T { int f(Shape s) { return switch (s) { case Circle c -> 1; case Rect r -> 2; }; } }
";
    let sealed_v2 = "\
sealed interface Shape permits Circle, Rect, Tri {}
final class Circle implements Shape {}
final class Rect implements Shape {}
final class Tri implements Shape {}
class T { int f(Shape s) { return switch (s) { case Circle c -> 1; case Rect r -> 2; }; } }
";
    let (mut sealed_db, sealed_file) = make_java_db(sealed_v1);
    assert_eq!(file_exhaustiveness(&sealed_db, sealed_file), []);
    sealed_db.set_file_text(sealed_file, sealed_v2);
    assert_eq!(file_exhaustiveness(&sealed_db, sealed_file), EXPR_DIAG);
    sealed_db.set_file_text(sealed_file, sealed_v1);
    assert_eq!(file_exhaustiveness(&sealed_db, sealed_file), []);
}
