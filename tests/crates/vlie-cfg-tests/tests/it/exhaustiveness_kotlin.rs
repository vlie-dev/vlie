// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! End-to-end tests for Kotlin `when` exhaustiveness through
//! `flow_diagnostics` and `file_flow_diagnostics` (`KNoElseInWhen` / `K22006`).

use vlie_cfg_queries::{file_flow_diagnostics, flow_diagnostics};
use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_gold::{GoldWriter, hir::collect_kotlin_functions};

const NO_ELSE: &[DiagnosticKind] = &[DiagnosticKind::KNoElseInWhen];

/// Collect `KNoElseInWhen` diagnostics from `file_flow_diagnostics` for `writer`.
fn file_when_diags(writer: &GoldWriter) -> Vec<DiagnosticKind> {
    let db = writer.test_db().db();
    let mut diags: Vec<_> = file_flow_diagnostics(db, writer.primary_file())
        .iter()
        .filter(|d| d.kind == DiagnosticKind::KNoElseInWhen)
        .map(|d| (d.range.start(), d.kind))
        .collect();
    diags.sort_by_key(|(start, _)| *start);
    diags.into_iter().map(|(_, k)| k).collect()
}

/// Collect `(kind, trimmed_slice)` for `KNoElseInWhen` diagnostics in `source`.
fn file_when_findings(source: &str) -> Vec<(DiagnosticKind, String)> {
    let fixture = GoldWriter::new(source, "T.kt", Language::Kotlin);
    let db = fixture.test_db().db();
    let mut found: Vec<_> = file_flow_diagnostics(db, fixture.primary_file())
        .iter()
        .filter(|d| d.kind == DiagnosticKind::KNoElseInWhen)
        .map(|d| {
            let text = source[usize::from(d.range.start())..usize::from(d.range.end())]
                .trim()
                .to_string();
            (d.range.start(), d.kind, text)
        })
        .collect();
    found.sort_by_key(|(start, ..)| *start);
    found.into_iter().map(|(_, k, t)| (k, t)).collect()
}

/// Check `KNoElseInWhen` diagnostics for every named function in `source`
/// using a single `GoldWriter` instance.
fn check_functions(source: &str, cases: &[(&str, &[DiagnosticKind])]) {
    let fixture = GoldWriter::new(source, "T.kt", Language::Kotlin);
    let db = fixture.test_db().db();
    let funcs = collect_kotlin_functions(fixture.test_db(), fixture.primary_file());
    for &(name, expected) in cases {
        let dotted = format!(".{name}");
        let (_, func) = funcs
            .iter()
            .find(|(label, _)| label == name || label.ends_with(&dotted))
            .unwrap_or_else(|| {
                let labels: Vec<_> = funcs.iter().map(|(l, _)| l.as_str()).collect();
                panic!("Kotlin function `{name}` not found in {labels:?}");
            });
        let mut actual: Vec<_> = flow_diagnostics(db, *func)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::KNoElseInWhen)
            .map(|d| (d.range.start(), d.kind))
            .collect();
        actual.sort_by_key(|(start, _)| *start);
        let actual: Vec<_> = actual.into_iter().map(|(_, k)| k).collect();
        assert_eq!(actual.as_slice(), expected, "function `{name}`");
    }
}

// ── Value positions, unused statements, lambda tails, and empty `when` ─────

#[test]
fn when_value_positions_vs_unused_statement_and_lambda_tails() {
    let source = r#"
fun sink(v: Any?) {}
fun asReturn(x: Int): Int { return when (x) { 1 -> 10; 2 -> 20 } }
fun asValInit(x: Int): Int { val r = when (x) { 1 -> 10 }; return r }
fun asExprBody(x: Int) = when (x) { 1 -> 10 }
fun asCallArg(x: Int) { sink(when (x) { 1 -> 10 }) }
fun asLocalFun(x: Int): Int {
    fun inner(y: Int): Int = when (y) { 1 -> 10 }
    return inner(x)
}
fun asValInsideLambda(x: Int): () -> Int = { val r = when (x) { 1 -> 10 }; r }
fun asUnusedStatement(x: Int) { when (x) { 1 -> sink(10); 2 -> sink(20) } }
fun asDirectLambdaTail() {
    val f: (Int) -> Unit = { x -> when (x) { 1 -> sink(10) } }
    sink(f)
}
fun asLambdaTailThroughIf() {
    val f: (Boolean, Int) -> Unit = { c, x -> if (c) { when (x) { 1 -> sink(10) } } else { sink(0) } }
    sink(f)
}
fun asLambdaTailThroughTry() {
    val f: (Int) -> Unit = { x -> try { when (x) { 1 -> sink(10) } } finally { sink(0) } }
    sink(f)
}
fun asLambdaTailThroughNestedWhen() {
    val f: (Int, Int) -> Unit = { x, y -> when (x) { 1 -> when (y) { 1 -> sink(10) }; else -> sink(0) } }
    sink(f)
}
fun finiteInLambdaTail() {
    val f: (Boolean) -> Unit = { b -> when (b) { true -> sink(1) } }
    sink(f)
}
fun emptyWhenUsed(x: Int): Any = when (x) {}
fun emptyFiniteStatement(b: Boolean) { when (b) {} }
fun twoNonExhaustiveWhens(x: Int, b: Boolean): Int {
    val a = when (x) { 1 -> 10 }
    when (b) { true -> sink(a) }
    return a
}
"#;
    check_functions(
        source,
        &[
            ("asReturn", NO_ELSE),
            ("asValInit", NO_ELSE),
            ("asExprBody", NO_ELSE),
            ("asCallArg", NO_ELSE),
            ("asLocalFun", NO_ELSE),
            ("asValInsideLambda", NO_ELSE),
            // Unused statements and open-type lambda tails do not emit K22006.
            ("asUnusedStatement", &[]),
            ("asDirectLambdaTail", &[]),
            ("asLambdaTailThroughIf", &[]),
            ("asLambdaTailThroughTry", &[]),
            ("asLambdaTailThroughNestedWhen", &[]),
            // A finite subject (`Boolean`) still requires exhaustiveness in a lambda tail.
            ("finiteInLambdaTail", NO_ELSE),
            // Empty `when` used as an expression is owned by `KEmptyWhenExpression` (K22004),
            // whereas an empty statement `when` over a finite subject emits `KNoElseInWhen`.
            ("emptyWhenUsed", &[]),
            ("emptyFiniteStatement", NO_ELSE),
            (
                "twoNonExhaustiveWhens",
                &[DiagnosticKind::KNoElseInWhen, DiagnosticKind::KNoElseInWhen],
            ),
        ],
    );
}

// ── Enum classes ───────────────────────────────────────────────────────────

#[test]
fn enum_class_when_complete_missing_else_multi_value_guards_and_statement() {
    let source = r#"
enum class Color { RED, GREEN, BLUE }
fun sink(v: Int) {}
fun complete(c: Color): Int = when (c) { Color.RED -> 1; Color.GREEN -> 2; Color.BLUE -> 3 }
fun missingExpr(c: Color): Int = when (c) { Color.RED -> 1; Color.GREEN -> 2 }
fun missingStatement(c: Color) { when (c) { Color.RED -> sink(1); Color.GREEN -> sink(2) } }
fun withElse(c: Color): Int = when (c) { Color.RED -> 1; else -> 0 }
fun multiValueComplete(c: Color): Int = when (c) { Color.RED, Color.GREEN -> 1; Color.BLUE -> 2 }
fun multiValueMissing(c: Color): Int = when (c) { Color.RED, Color.GREEN -> 1 }
fun wholeEnumTypeTest(c: Color): Int = when (c) { is Color -> 1 }
fun guardedBranchNotUnconditional(c: Color, flag: Boolean): Int = when (c) {
    Color.RED -> 1
    Color.GREEN -> 2
    Color.BLUE if flag -> 3
}
"#;
    check_functions(
        source,
        &[
            ("complete", &[]),
            ("missingExpr", NO_ELSE),
            ("missingStatement", NO_ELSE),
            ("withElse", &[]),
            ("multiValueComplete", &[]),
            ("multiValueMissing", NO_ELSE),
            ("wholeEnumTypeTest", &[]),
            ("guardedBranchNotUnconditional", NO_ELSE),
        ],
    );

    // Diagnostic span highlights the `when` keyword itself.
    let single = "enum class E { A, B }\nfun f(e: E): Int = when (e) { E.A -> 1 }\n";
    assert_eq!(
        file_when_findings(single),
        [(DiagnosticKind::KNoElseInWhen, "when".to_string())]
    );
}

// ── Sealed classes, sealed interfaces, objects, and nested hierarchies ─────

#[test]
fn sealed_class_and_interface_direct_objects_nested_and_negated_type_tests() {
    let source = r#"
sealed class Expr {
    class Lit(val n: Int) : Expr()
    object Zero : Expr()
    data object One : Expr()
}
sealed interface Shape
class Circle : Shape
class Rect : Shape
sealed interface Tree
sealed class Branch : Tree
class LeafA : Branch()
class LeafB : Branch()
object LeafC : Tree
sealed interface Token
enum class Keyword : Token { IF, ELSE }
class Ident : Token
fun sink(v: Int) {}

fun sealedClassComplete(e: Expr): Int = when (e) { is Expr.Lit -> e.n; Expr.Zero -> 0; Expr.One -> 1 }
fun sealedClassObjectsByIs(e: Expr): Int = when (e) { is Expr.Lit -> e.n; is Expr.Zero -> 0; is Expr.One -> 1 }
fun sealedClassMissing(e: Expr): Int = when (e) { is Expr.Lit -> e.n; Expr.Zero -> 0 }
fun sealedClassMissingStmt(e: Expr) { when (e) { is Expr.Lit -> sink(e.n); Expr.Zero -> sink(0) } }
fun sealedClassWithElse(e: Expr): Int = when (e) { is Expr.Lit -> e.n; else -> 0 }
fun sealedInterfaceComplete(s: Shape): Int = when (s) { is Circle -> 1; is Rect -> 2 }
fun sealedInterfaceMissing(s: Shape): Int = when (s) { is Circle -> 1 }
fun nestedAllLeaves(t: Tree): Int = when (t) { is LeafA -> 1; is LeafB -> 2; LeafC -> 3 }
fun nestedViaIntermediate(t: Tree): Int = when (t) { is Branch -> 1; LeafC -> 2 }
fun nestedMissingLeaf(t: Tree): Int = when (t) { is LeafA -> 1; LeafC -> 3 }
fun negatedAndPositive(t: Tree): Int = when (t) { is LeafA -> 1; !is LeafA -> 2 }
fun negatedAlone(t: Tree): Int = when (t) { !is LeafA -> 2 }
fun sealedWithEnumEntries(tok: Token): Int = when (tok) { Keyword.IF -> 1; Keyword.ELSE -> 2; is Ident -> 3 }
fun sealedWithEnumType(tok: Token): Int = when (tok) { is Keyword -> 1; is Ident -> 2 }
fun sealedWithEnumMissing(tok: Token): Int = when (tok) { Keyword.IF -> 1; is Ident -> 2 }
"#;
    check_functions(
        source,
        &[
            ("sealedClassComplete", &[]),
            ("sealedClassObjectsByIs", &[]),
            ("sealedClassMissing", NO_ELSE),
            ("sealedClassMissingStmt", NO_ELSE),
            ("sealedClassWithElse", &[]),
            ("sealedInterfaceComplete", &[]),
            ("sealedInterfaceMissing", NO_ELSE),
            ("nestedAllLeaves", &[]),
            ("nestedViaIntermediate", &[]),
            ("nestedMissingLeaf", NO_ELSE),
            ("negatedAndPositive", &[]),
            ("negatedAlone", NO_ELSE),
            ("sealedWithEnumEntries", &[]),
            ("sealedWithEnumType", &[]),
            ("sealedWithEnumMissing", NO_ELSE),
        ],
    );
}

#[test]
fn generic_sealed_classes_and_bounded_type_parameters() {
    let source = r#"
sealed class Outcome<out T> {
    class Ok<T>(val value: T) : Outcome<T>()
    class Err(val reason: String) : Outcome<Nothing>()
}
sealed interface Flag
object On : Flag
object Off : Flag

fun genericComplete(o: Outcome<Int>): Int = when (o) { is Outcome.Ok -> o.value; is Outcome.Err -> -1 }
fun genericMissing(o: Outcome<Int>): Int = when (o) { is Outcome.Ok -> o.value }
fun genericCoveredByRoot(o: Outcome<Int>): Int = when (o) { is Outcome -> 1 }
fun <T : Flag> boundedParamComplete(x: T): Int = when (x) { On -> 1; Off -> 0 }
fun <T : Flag> boundedParamMissing(x: T): Int = when (x) { On -> 1 }
fun <T : Flag?> definitelyNonNullComplete(x: T & Any): Int = when (x) { On -> 1; Off -> 0 }
fun <T : Flag?> definitelyNonNullMissing(x: T & Any): Int = when (x) { On -> 1 }
"#;
    check_functions(
        source,
        &[
            ("genericComplete", &[]),
            ("genericMissing", NO_ELSE),
            ("genericCoveredByRoot", &[]),
            ("boundedParamComplete", &[]),
            ("boundedParamMissing", NO_ELSE),
            ("definitelyNonNullComplete", &[]),
            ("definitelyNonNullMissing", NO_ELSE),
        ],
    );
}

// ── Boolean ────────────────────────────────────────────────────────────────

#[test]
fn boolean_when_exhaustiveness_expression_and_statement() {
    let source = r#"
fun sink(v: Int) {}
fun complete(b: Boolean): Int = when (b) { true -> 1; false -> 0 }
fun missingFalseExpr(b: Boolean): Int = when (b) { true -> 1 }
fun missingFalseStmt(b: Boolean) { when (b) { true -> sink(1) } }
fun withElse(b: Boolean): Int = when (b) { true -> 1; else -> 0 }
fun combinedTrueFalse(b: Boolean): Int = when (b) { true, false -> 1 }
"#;
    check_functions(
        source,
        &[
            ("complete", &[]),
            ("missingFalseExpr", NO_ELSE),
            ("missingFalseStmt", NO_ELSE),
            ("withElse", &[]),
            ("combinedTrueFalse", &[]),
        ],
    );
}

// ── Nullable subjects, smart casts, nullable type tests, and subject `val` ─

#[test]
fn nullable_enum_sealed_and_boolean_require_null_unless_smart_cast_or_nullable_is() {
    let source = r#"
enum class Dir { N, S }
sealed interface Node
class Leaf : Node
class Inner : Node

fun enumMissingNull(d: Dir?): Int = when (d) { Dir.N -> 1; Dir.S -> 2 }
fun enumComplete(d: Dir?): Int = when (d) { Dir.N -> 1; Dir.S -> 2; null -> 0 }
fun enumSmartCastIf(d: Dir?): Int {
    if (d != null) { return when (d) { Dir.N -> 1; Dir.S -> 2 } }
    return 0
}
fun enumEarlyReturn(d: Dir?): Int {
    if (d == null) return 0
    return when (d) { Dir.N -> 1; Dir.S -> 2 }
}
fun sealedMissingNull(n: Node?): Int = when (n) { is Leaf -> 1; is Inner -> 2 }
fun sealedComplete(n: Node?): Int = when (n) { is Leaf -> 1; is Inner -> 2; null -> 0 }
fun sealedNullableTypeTestCoversNull(n: Node?): Int = when (n) { is Leaf? -> 1; is Inner -> 2 }
fun sealedNegatedNullableMissesNull(n: Node?): Int = when (n) { !is Leaf? -> 1; is Leaf -> 2 }
fun sealedSmartCast(n: Node?): Int {
    if (n != null) { return when (n) { is Leaf -> 1; is Inner -> 2 } }
    return 0
}
fun boolMissingNull(b: Boolean?): Int = when (b) { true -> 1; false -> 2 }
fun boolComplete(b: Boolean?): Int = when (b) { true -> 1; false -> 2; null -> 0 }
fun boolSmartCast(b: Boolean?): Int {
    if (b != null) { return when (b) { true -> 1; false -> 2 } }
    return 0
}
fun subjectValMissingNull(d: Dir?): Int = when (val x = d) { Dir.N -> 1; Dir.S -> 2 }
fun subjectValComplete(d: Dir?): Int = when (val x = d) { Dir.N -> 1; Dir.S -> 2; null -> 0 }
"#;
    check_functions(
        source,
        &[
            ("enumMissingNull", NO_ELSE),
            ("enumComplete", &[]),
            ("enumSmartCastIf", &[]),
            ("enumEarlyReturn", &[]),
            ("sealedMissingNull", NO_ELSE),
            ("sealedComplete", &[]),
            ("sealedNullableTypeTestCoversNull", &[]),
            ("sealedNegatedNullableMissesNull", NO_ELSE),
            ("sealedSmartCast", &[]),
            ("boolMissingNull", NO_ELSE),
            ("boolComplete", &[]),
            ("boolSmartCast", &[]),
            ("subjectValMissingNull", NO_ELSE),
            ("subjectValComplete", &[]),
        ],
    );
}

// ── Subjectless `when`, open types, class bodies, and dataflow narrowing ───

#[test]
fn subjectless_when_is_skipped_by_flow_diagnostics() {
    // Subjectless `when { ... }` lowers with a synthetic `true` scrutinee that
    // has no source handle; `vlie-syntax-check-kotlin` owns its K22006 check,
    // so flow analysis must not emit it for expression or statement forms.
    let source = r#"
fun sink(v: Int) {}
fun exprNoElse(a: Boolean, b: Boolean): Int = when { a -> 1; b -> 2 }
fun exprWithElse(a: Boolean): Int = when { a -> 1; else -> 2 }
fun statementForm(a: Boolean) { when { a -> sink(1) } }
"#;
    check_functions(
        source,
        &[
            ("exprNoElse", &[]),
            ("exprWithElse", &[]),
            ("statementForm", &[]),
        ],
    );
}

#[test]
fn open_types_int_string_open_class_and_nullable_nothing() {
    let source = r#"
open class Base
class Sub : Base()
fun sink(v: Int) {}

fun intExprMissing(n: Int): Int = when (n) { 1 -> 10; 2 -> 20 }
fun intExprWithElse(n: Int): Int = when (n) { 1 -> 10; else -> 0 }
fun intExprSelfTypeTest(n: Int): Int = when (n) { is Int -> n }
fun intStatement(n: Int) { when (n) { 1 -> sink(10) } }
fun stringExprMissing(s: String): Int = when (s) { "a" -> 1; "b" -> 2 }
fun stringExprWithElse(s: String): Int = when (s) { "a" -> 1; else -> 0 }
fun stringStatement(s: String) { when (s) { "a" -> sink(1) } }
fun openClassSubOnly(b: Base): Int = when (b) { is Sub -> 1 }
fun openClassSuperType(b: Base): Int = when (b) { is Sub -> 1; is Base -> 2 }
fun openClassWithElse(b: Base): Int = when (b) { is Sub -> 1; else -> 2 }
fun openClassStatement(b: Base) { when (b) { is Sub -> sink(1) } }
fun nullableNothingCovered(n: Nothing?): Int = when (n) { null -> 0 }
fun nullableNothingMissing(n: Nothing?): Int = when (n) { is String -> 1 }
"#;
    check_functions(
        source,
        &[
            ("intExprMissing", NO_ELSE),
            ("intExprWithElse", &[]),
            ("intExprSelfTypeTest", &[]),
            ("intStatement", &[]),
            ("stringExprMissing", NO_ELSE),
            ("stringExprWithElse", &[]),
            ("stringStatement", &[]),
            ("openClassSubOnly", NO_ELSE),
            ("openClassSuperType", &[]),
            ("openClassWithElse", &[]),
            ("openClassStatement", &[]),
            ("nullableNothingCovered", &[]),
            ("nullableNothingMissing", NO_ELSE),
        ],
    );
}

#[test]
fn class_methods_property_getters_init_blocks_and_dataflow_narrowing() {
    let source = r#"
enum class Light { RED, YELLOW, GREEN }
sealed interface Choice
class Left : Choice
class Right : Choice
fun sink(v: Int) {}

class Holder(val light: Light) {
    val code: Int
        get() = when (light) { Light.RED -> 1; Light.YELLOW -> 2 }

    init {
        when (light) { Light.RED -> sink(1); Light.YELLOW -> sink(2) }
    }

    fun methodMissing(): Int = when (light) { Light.RED -> 1 }
}

fun enumRuledOut(l: Light): Int {
    if (l == Light.RED) return 1
    return when (l) { Light.YELLOW -> 2; Light.GREEN -> 3 }
}

fun sealedRuledOut(c: Choice): Int {
    if (c is Left) return 1
    return when (c) { is Right -> 2 }
}
"#;
    // Getter + init block + class method each report one `KNoElseInWhen`; the two
    // dataflow-narrowed functions report none.
    assert_eq!(
        file_when_findings(source),
        vec![
            (DiagnosticKind::KNoElseInWhen, "when".to_string()),
            (DiagnosticKind::KNoElseInWhen, "when".to_string()),
            (DiagnosticKind::KNoElseInWhen, "when".to_string()),
        ]
    );
    check_functions(
        source,
        &[
            ("methodMissing", NO_ELSE),
            ("enumRuledOut", &[]),
            ("sealedRuledOut", &[]),
        ],
    );

    // A syntax error (`Expr::Missing`) suppresses `missing_when_branches`.
    let broken = "enum class E { A, B }\nfun f(e: E): Int { val bad = (1 + )\n return when (e) { E.A -> 1 } }\n";
    assert_eq!(file_when_findings(broken), []);
}

// ── Incremental recomputation (single-file and cross-file) ─────────────────

#[test]
fn incremental_edits_adding_sealed_subclass_or_enum_entry_flip_exhaustiveness() {
    let enum_v1 = "enum class Light { RED, GREEN }\nfun f(l: Light): Int = when (l) { Light.RED -> 1; Light.GREEN -> 2 }\n";
    let enum_v2 = "enum class Light { RED, GREEN, YELLOW }\nfun f(l: Light): Int = when (l) { Light.RED -> 1; Light.GREEN -> 2 }\n";
    let enum_v3 = "enum class Light { RED, GREEN, YELLOW }\nfun f(l: Light): Int = when (l) { Light.RED -> 1; Light.GREEN -> 2; Light.YELLOW -> 3 }\n";

    let mut enum_writer = GoldWriter::new(enum_v1, "T.kt", Language::Kotlin);
    assert_eq!(file_when_diags(&enum_writer), []);
    enum_writer.set_file_text(0, enum_v2);
    assert_eq!(file_when_diags(&enum_writer), NO_ELSE);
    enum_writer.set_file_text(0, enum_v3);
    assert_eq!(file_when_diags(&enum_writer), []);

    let sealed_v1 = "\
sealed class State { object Idle : State(); object Busy : State() }
fun f(s: State): Int = when (s) { State.Idle -> 1; State.Busy -> 2 }
";
    let sealed_v2 = "\
sealed class State { object Idle : State(); object Busy : State(); object Done : State() }
fun f(s: State): Int = when (s) { State.Idle -> 1; State.Busy -> 2 }
";
    let sealed_v3 = "\
sealed class State { object Idle : State(); object Busy : State(); object Done : State() }
fun f(s: State): Int = when (s) { State.Idle -> 1; State.Busy -> 2; State.Done -> 3 }
";

    let mut sealed_writer = GoldWriter::new(sealed_v1, "T.kt", Language::Kotlin);
    assert_eq!(file_when_diags(&sealed_writer), []);
    sealed_writer.set_file_text(0, sealed_v2);
    assert_eq!(file_when_diags(&sealed_writer), NO_ELSE);
    sealed_writer.set_file_text(0, sealed_v3);
    assert_eq!(file_when_diags(&sealed_writer), []);

    // Cross-file sealed hierarchy in the same package: adding a subtype in file 0
    // invalidates exhaustiveness in file 1.
    let cross_file = "\
// ===== file: Events.kt =====
package demo
sealed interface Event
class Click : Event
// ===== file: Handler.kt =====
package demo
class Scroll : Event
fun handle(e: Event): Int = when (e) { is Click -> 1; is Scroll -> 2 }
";
    let mut cross_writer = GoldWriter::new(cross_file, "Handler.kt", Language::Kotlin);
    assert_eq!(file_when_diags(&cross_writer), []);
    cross_writer.set_file_text(
        0,
        "package demo\nsealed interface Event\nclass Click : Event\nclass Key : Event\n",
    );
    assert_eq!(file_when_diags(&cross_writer), NO_ELSE);
    cross_writer.set_file_text(
        0,
        "package demo\nsealed interface Event\nclass Click : Event\n",
    );
    assert_eq!(file_when_diags(&cross_writer), []);
}
