// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::Expr;
use vlie_test_mocks::TestDb;
use vlie_type_model::Nullability;

/// REQ-2252: an update reads the variable at its smart cast type and leaves
/// it with the type of the value it writes.
#[test]
fn updates_replace_the_fact_after_typing_the_operand() {
    let updates = ["x++", "x--", "++x", "--x", "x += 1", "x -= 1"];
    let number = updates.map(|update| (update, "Int", Nullability::NotNull));
    let nullable = ["x += 1", "x -= 1"].map(|update| (update, "V", Nullability::Nullable));
    for (update, class, written) in number.into_iter().chain(nullable) {
        let source = format!(
            "fun f(n: {class}?) {{ var x = n; x!!; {update}; x }}\n\
             class V {{ operator fun plus(i: Int): V? = null\n\
             operator fun minus(i: Int): V? = null }}"
        );
        let (mut db, file) = TestDb::single_kotlin(&source);
        db.seal_workspace();
        let db = db.db();
        let func = vlie_hir_queries::file_functions(db, file)[0];
        let hir = vlie_hir_queries::function_body(db, func);
        let result = vlie_inference_bodies::inference(db, func);
        let operand = hir
            .body
            .exprs
            .iter()
            .find_map(|(_, expr)| match expr {
                Expr::CompoundAssign { target, .. }
                | Expr::PreIncrement { target }
                | Expr::PreDecrement { target }
                | Expr::PostIncrement { target }
                | Expr::PostDecrement { target } => Some(*target),
                _ => None,
            })
            .expect("an update operand");
        let tail = hir.body.body_expr.expect("a block ending in x");
        assert_eq!(
            result
                .expr_types
                .get(operand)
                .expect("the update operand's type")
                .nullability(db),
            Nullability::NotNull,
            "{update}"
        );
        assert_eq!(
            result
                .expr_types
                .get(tail)
                .expect("the final read's type")
                .nullability(db),
            written,
            "{class} {update}"
        );
    }
}

#[test]
fn deferred_lambda_does_not_inherit_later_guard() {
    // Use a source-declared property so missing classpath members cannot
    // mask a failure to retain the deferred lambda's entry facts.
    let source = "\
fun f(x: Text?): (Int) -> Int {
    val g = { a -> x.length }
    if (x == null) return { a: Int -> 0 }
    return g
}
class Text { val length: Int = 1 }";
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let db = db.db();
    let func = vlie_hir_queries::file_functions(db, file)[0];
    let result = vlie_inference_bodies::inference(db, func);
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::KUnsafeCall),
        "expected K12004 inside deferred lambda before guard, got: {:?}",
        result.diagnostics
    );
}

#[test]
fn while_type_disjunction_preserves_non_null_receiver() {
    let source = include_str!(
        "../../../../../tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_nullable_disjunction.kt"
    );
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let db = db.db();
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let functions = vlie_hir_queries::file_functions(db, file);
    for (name, expected) in [
        ("walkUnsafe", Nullability::Nullable),
        ("walk", Nullability::NotNull),
    ] {
        let func = functions
            .iter()
            .copied()
            .find(|f| {
                f.function_item(db, tree)
                    .is_some_and(|item| item.name.as_str() == name)
            })
            .expect("walk function");
        let hir = vlie_hir_queries::function_body(db, func);
        let result = vlie_inference_bodies::inference(db, func);
        let receiver = hir
            .body
            .exprs
            .iter()
            .find_map(|(_, expr)| match expr {
                Expr::FieldAccess { receiver, name } if name == "next" => Some(*receiver),
                _ => None,
            })
            .expect("receiver of current.next");
        assert_eq!(
            result
                .expr_types
                .get(receiver)
                .expect("receiver type")
                .nullability(db),
            expected,
            "receiver in {name}"
        );
    }
}

fn read_nullabilities(source: &str, fn_name: &str) -> Vec<Nullability> {
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let db = db.db();
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let func = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .find(|f| {
            f.function_item(db, tree)
                .is_some_and(|item| item.name.as_str() == fn_name)
        })
        .unwrap_or_else(|| panic!("function `{fn_name}` not found"));
    let hir = vlie_hir_queries::function_body(db, func);
    let result = vlie_inference_bodies::inference(db, func);
    let mut reads: Vec<(rowan::TextSize, Nullability)> = hir
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Call {
                receiver: Some(recv),
                method_name,
                ..
            } if method_name.as_str() == "use" => {
                let range = hir
                    .source_map
                    .expr_source(id)
                    .and_then(|p| p.as_ref())?
                    .file_range(vlie_hir_queries::body_base_offset(db, func));
                let ty = result.expr_types.get(*recv)?;
                Some((range.start(), ty.nullability(db)))
            }
            _ => None,
        })
        .collect();
    reads.sort_by_key(|(pos, _)| *pos);
    reads.into_iter().map(|(_, n)| n).collect()
}

#[test]
fn property_narrowings_are_keyed_by_receiver_and_cleared_on_write() {
    let source = "\
import kotlin.contracts.*

fun <T : Any> checkNotNull(value: T?): T {
    contract { returns() implies (value != null) }
    if (value == null) throw IllegalStateException()
    return value
}

fun String.use() {}

class Receiver(val p: String?)

class Enclosing(var p: String?) {
    fun Receiver.writeOuter() {
        if (this.p == null) return
        this@Enclosing.p = null
        this.p.use()
        p.use()
    }

    fun Receiver.guardOuter() {
        if (this@Enclosing.p != null) {
            this.p.use()
            p.use()
        }
    }
}

class Same(val p: String?) {
    fun Same.distinct() {
        if (this@Same.p == null) return
        this.p.use()
        this@Same.p.use()
    }

    fun Same.checkedExtension() {
        checkNotNull(this@checkedExtension.p)
        this.p.use()
        p.use()
        this@Same.p.use()
    }

    fun alias() {
        if (this@Same.p == null) return
        p.use()
        this.p.use()
    }

    inner class Inner(val p: String?) {
        fun outerGuard() {
            if (this@Same.p == null) return
            this@Same.p.use()
            this.p.use()
        }
    }
}

val topProp: String? = null

class UsesTop {
    fun topGuard() {
        if (topProp == null) return
        topProp.use()
    }
}

class MutableProp(var p: String?) {
    fun clearExplicit() {
        if (p == null) return
        p.use()
        this.p = null
        p.use()
    }

    fun clearLoop(c: Boolean) {
        if (p == null) return
        while (c) {
            this.p = null
            p.use()
        }
    }
}
";
    assert_eq!(
        read_nullabilities(source, "writeOuter"),
        vec![Nullability::NotNull, Nullability::NotNull]
    );
    assert_eq!(
        read_nullabilities(source, "guardOuter"),
        vec![Nullability::Nullable, Nullability::Nullable]
    );
    assert_eq!(
        read_nullabilities(source, "distinct"),
        vec![Nullability::Nullable, Nullability::NotNull]
    );
    assert_eq!(
        read_nullabilities(source, "checkedExtension"),
        vec![
            Nullability::NotNull,
            Nullability::NotNull,
            Nullability::Nullable
        ]
    );
    assert_eq!(
        read_nullabilities(source, "alias"),
        vec![Nullability::NotNull, Nullability::NotNull]
    );
    assert_eq!(
        read_nullabilities(source, "outerGuard"),
        vec![Nullability::NotNull, Nullability::Nullable]
    );
    assert_eq!(
        read_nullabilities(source, "topGuard"),
        vec![Nullability::NotNull]
    );
    assert_eq!(
        read_nullabilities(source, "clearExplicit"),
        vec![Nullability::NotNull, Nullability::Nullable]
    );
    assert_eq!(
        read_nullabilities(source, "clearLoop"),
        vec![Nullability::Nullable]
    );
}

#[test]
fn local_return_through_finally_clears_finally_writes() {
    let source = "\
fun <R> inlineLike(block: () -> R): R = block()

class C(var p: String?) {
    fun String.use() {}

    fun writeInFinallyOnLocalReturn(c: Boolean) {
        if (this.p == null) return
        inlineLike {
            try {
                if (c) return@inlineLike
            } finally {
                this.p = null
            }
        }
        this.p.use()
    }

    fun writeInCall() {
        if (this.p == null) return
        inlineLike { this.p = null }
        this.p.use()
    }

    fun deferredWrite() {
        if (this.p == null) return
        val callback = { this.p = null }
        this.p.use()
    }
}
";
    assert_eq!(
        read_nullabilities(source, "writeInFinallyOnLocalReturn"),
        vec![Nullability::Nullable]
    );
    assert_eq!(
        read_nullabilities(source, "writeInCall"),
        vec![Nullability::Nullable]
    );
    assert_eq!(
        read_nullabilities(source, "deferredWrite"),
        vec![Nullability::NotNull]
    );
}
/// REQ-2252: each link of a safe-call chain runs only when the links before
/// it gave a value, so its arguments read the chain's receiver as non-null.
/// The fact ends with the chain, and with a write in an earlier link.
#[test]
fn safe_call_chain_narrows_its_receiver_in_every_link() {
    const LINK: &str = "class V { fun use(): Int = 0; fun link(n: Int): V? = null }\n\
                         fun <T> callback(block: () -> T): T = block()\n";
    for (body, expected) in [
        (
            "x?.link(x.use())?.link(x.use())?.link(x.use()); x.use()",
            [
                Nullability::NotNull,
                Nullability::NotNull,
                Nullability::NotNull,
                Nullability::Nullable,
            ]
            .as_slice(),
        ),
        (
            "x?.link(run { x = null; 0 })?.link(x.use())",
            [Nullability::Nullable].as_slice(),
        ),
        (
            "x?.link(callback { x = V(); 0 })?.link(x.use())",
            [Nullability::NotNull].as_slice(),
        ),
    ] {
        let source = format!("{LINK}fun f(v: V?) {{ var x = v; {body} }}");
        assert_eq!(read_nullabilities(&source, "f"), expected, "{body}");
    }
}

#[test]
fn member_contract_substitutes_receiver_class_type_arguments() {
    let source = "\
import kotlin.contracts.ExperimentalContracts
import kotlin.contracts.contract

class BoxItem {
    fun tag(): Int = 1
}

open class Box<T> {
    @OptIn(ExperimentalContracts::class)
    fun isLeaf(): Boolean {
        contract { returns(true) implies (this@Box is Leaf<T>) }
        return this is Leaf<*>
    }
}

class Leaf<T>(val value: T) : Box<T>()

fun inspect(b: Box<BoxItem>): Int =
    if (b.isLeaf()) b.value.tag() else 0
";
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let db = db.db();
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let func = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .find(|f| {
            f.function_item(db, tree)
                .is_some_and(|i| i.name.as_str() == "inspect")
        })
        .expect("inspect function");
    let result = vlie_inference_bodies::inference(db, func);
    assert!(
        result.diagnostics.is_empty(),
        "expected receiver class type arg T -> BoxItem to be substituted cleanly, got: {:?}",
        result.diagnostics
    );
    let hir = vlie_hir_queries::function_body(db, func);
    let value_field = hir
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::FieldAccess { name, .. } if name == "value" => Some(id),
            _ => None,
        })
        .expect("b.value expression");
    let value_ty = result.expr_types.get(value_field).expect("b.value type");
    assert!(
        !value_ty.has_type_param(db),
        "expected substituted BoxItem, not uninstantiated type param: {:?}",
        value_ty.kind(db)
    );
    assert!(
        matches!(
            value_ty.kind(db),
            vlie_type_model::TypeKind::Applied { base, .. }
                if base.fqn(db).class_path.last().map(|s| s.as_str()) == Some("BoxItem")
        ),
        "expected BoxItem, got {:?}",
        value_ty.kind(db)
    );
}

#[test]
fn guarded_assignment_in_loop_preserves_non_null_receiver() {
    let source = include_str!(
        "../../../../../tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_guarded_assignment_in_loop.kt"
    );
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let db = db.db();
    let tree = vlie_item_tree::queries::item_tree(db, file);
    for (name, expected) in [
        ("evaluateNullable", Nullability::Nullable),
        ("evaluate", Nullability::NotNull),
    ] {
        let func = vlie_hir_queries::file_functions(db, file)
            .into_iter()
            .find(|f| {
                f.function_item(db, tree)
                    .is_some_and(|item| item.name.as_str() == name)
            })
            .unwrap_or_else(|| panic!("function `{name}` not found"));
        let hir = vlie_hir_queries::function_body(db, func);
        let result = vlie_inference_bodies::inference(db, func);
        let receiver = hir
            .body
            .exprs
            .iter()
            .find_map(|(_, expr)| match expr {
                Expr::FieldAccess { receiver, name } if name == "count" => Some(*receiver),
                _ => None,
            })
            .expect("attempt.count receiver");
        assert_eq!(
            result
                .expr_types
                .get(receiver)
                .expect("the receiver's inferred type")
                .nullability(db),
            expected,
            "{name}"
        );
    }
}
