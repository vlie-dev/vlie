// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

/// Regression test: a bytecode method whose OWN return type is one of
/// its declaring class's type parameters, while the method also
/// declares its own separate type parameter (`Optional<T>`'s own `T`,
/// returned by `<X extends Throwable> T orElseThrow(Supplier<? extends
/// X> exceptionSupplier)`, which declares `X`) — both at the same
/// positional index (0) — used to resolve both bare names to an
/// identically-tagged `TypeKind::TypeParam { owner, index }` placeholder
/// (a single combined class+method name list resolved under one shared
/// synthetic owner), so the method-level solving step substituted `T`'s
/// placeholder using `X`'s solved value instead, silently discarding the
/// receiver's own actual type argument.
/// Regression test: a *non-generic* class's own static generic method
/// whose declared return type names one of the class's own **nested
/// types** (`API`'s own `<T1, T2> For2List<T1, T2> For(List<T1>,
/// List<T2>)`, `For2List` being nested inside `API`) must resolve that
/// nested type, not collapse to `Error`. `resolve_generic_method`'s own
/// nested-type-lookup owner was gated on the enclosing class *itself*
/// declaring type parameters — irrelevant to whether nested-type lookup
/// is needed at all, so a bare reference to a sibling nested type from
/// inside a non-generic class's own generic method always failed,
/// poisoning the call's return type (and everything chained off it) to
/// `Error`.
#[test]
fn generic_static_method_of_a_non_generic_class_resolves_its_own_nested_return_type() {
    let (mut db, sf) = TestDb::single_java(
        r#"interface Function<A, B> { B apply(A a); }
            class API {
                static <T1, T2> Box<T1, T2> pair(T1 t1, T2 t2) { return new Box<T1, T2>(t1, t2); }
                static void use() {
                    pair(1, "x").yield_(a -> a);
                }
                static class Box<T1, T2> {
                    Box(T1 t1, T2 t2) {}
                    <R> Box<T1, T2> yield_(Function<T1, R> f) { return this; }
                }
            }
            "#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
        "a chained call on a non-generic class's own generic static method's \
             return type must resolve, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a lambda argument's own body shape (JLS
/// §15.27.2/§15.27.3 void/value-compatibility) must disambiguate
/// between two same-arity overloads whose SAM shapes differ only in
/// return-voidness — a `return null;`-shaped body is value-compatible
/// only, so it must never look simultaneously applicable to a
/// `void`-returning target too (vavr's `FutureTest.java`-shaped false
/// positive: `blocking(() -> { computation.run(); return null; })`
/// against sibling overloads `blocking(CheckedRunnable)` /
/// `blocking(Callable<T>)`).
#[test]
fn lambda_void_value_compatibility_disambiguates_same_arity_sam_overloads() {
    let (mut db, sf) = TestDb::single_java(
        r#"interface CheckedRunnable { void run() throws Throwable; }
            interface Callable<T> { T call() throws Exception; }
            class Client {
                static <T> T blocking(Callable<T> c) { return null; }
                static Client blocking(CheckedRunnable r) { return null; }
                static void computation() {}
                static Object m() {
                    return blocking(() -> {
                        computation();
                        return null;
                    });
                }
            }
            "#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation
        )),
        "a value-compatible-only lambda body must not look applicable to a \
             void-returning overload too, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a fully package-qualified static generic call
/// (`io.vavr.collection.List.of(5, 6, 7)`-shaped) must resolve its
/// qualifier to the real declaring type, not fall through to a bare
/// `Object` receiver. Before this fix, every leading segment of a
/// dotted package/type qualifier (`a`, then `a.Bag`) inferred as
/// `Error`/`Object` in expression position — `infer_path` and
/// `infer_field_access` only ever recognized a *single-segment* bare
/// name as a possible type reference — so the call resolved against
/// `Object`'s own (nonexistent) `of` member and reported
/// `UnresolvedMethod`, or (the real corpus's less severe variant, once
/// this exact single-package-hop shape happened to half-resolve some
/// other way) silently produced a wrong, unsubstituted type. vavr's own
/// test suite uses this exact fully-qualified form to disambiguate
/// `io.vavr.collection.List` from `java.util.List`.
#[test]
fn package_qualified_static_generic_vararg_call_resolves_its_qualifier_type() {
    let mut db = TestDb::new();
    db.add_java(
        r#"package a;
            public interface Bag<T> {
                static <T> Bag<T> of(T... elements) { return null; }
            }
            "#,
    );
    let (sf, _) = db.add_java(
        r#"package b;
            public class Client {
                void use() {
                    a.Bag<Integer> ignored = a.Bag.of(1, 2, 3);
                }
            }
            "#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        diags.is_empty(),
        "a.Bag.of(1, 2, 3) must resolve to Bag<Integer> through the \
             fully package-qualified receiver a.Bag, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: JLS §15.12.2.5's "more specific" comparison between
/// two vararg overloads of *different declared arity* (one from a
/// subclass narrowing an ancestor's own same-named vararg method with
/// an extra fixed leading param) must compare their *expanded*
/// (invocation-arity) signatures, not require the two candidates'
/// declared param lists to have the exact same length — vavr's
/// `AbstractSortedSetTest.of(naturalOrder(), 1, 2, 3, 4)`-shaped false
/// positive: `of(Comparator<? super T>, T...)` (2 declared params) vs.
/// an inherited `of(T...)` (1 declared param) both apply to a 5-arg
/// call, and the former is unambiguously more specific once expanded
/// out to the same length — but a length-mismatch bailout made neither
/// ever dominate the other, reporting a real, unambiguous call as
/// ambiguous.
#[test]
fn vararg_overloads_of_different_declared_arity_compare_via_their_expanded_signatures() {
    let (mut db, sf) = TestDb::single_java(
        r#"interface Comparator<T> {}
            class Ancestor {
                protected <T> Object of(T element) { return null; }
                protected <T> Object of(T... elements) { return null; }
            }
            class Client extends Ancestor {
                protected <T> Object of(Comparator<? super T> comparator, T element) { return null; }
                protected <T> Object of(Comparator<? super T> comparator, T... elements) { return null; }
                void use(Comparator<Integer> cmp) {
                    of(cmp, 1, 2, 3, 4);
                }
            }
            "#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation
        )),
        "of(cmp, 1, 2, 3, 4) must resolve unambiguously to Client's own \
             of(Comparator, T...) over the inherited of(T...), got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: overload-applicability disambiguation between two
/// same-arity generic candidates must not lose a candidate's own
/// declared type-param bound — vavr's `API.java` `PriorityQueue(T...
/// elements) { return PriorityQueue.of(elements); }` shape, direct-array-
/// passing a self-bounded `T extends Comparable<? super T>` vararg array
/// to a sibling `of` that overloads both `of(T element)` and
/// `of(T... elements)`. Before this fix, disambiguation resolved each
/// candidate's own type param through a synthetic per-candidate
/// `TypeId` whose bound data is unreachable via `vlie_declaration_index::type_decl`
/// (it always reports no bounds for that synthetic origin), so a bare
/// `T` read as fully unconstrained — letting the fixed-arity
/// `of(T element)` wrongly pass applicability against the array argument
/// (`Array <: Object`) and win by declaration order over the real
/// `of(T... elements)` vararg match. The winning fixed-arity candidate
/// then bound its own `T` to the *whole array type*, which never
/// satisfies its own `Comparable<? super T>` bound.
#[test]
fn overload_disambiguation_keeps_a_generic_candidates_own_bound_against_an_array_argument() {
    let (mut db, sf) = TestDb::single_java(
        r#"interface Comparable<T> {}
            class Value<T extends Comparable<? super T>> {
                static <T extends Comparable<? super T>> Value<T> of(T element) { return null; }
                static <T extends Comparable<? super T>> Value<T> of(T... elements) { return null; }
            }
            class Client {
                static <T extends Comparable<? super T>> Value<T> make(T... elements) {
                    return Value.of(elements);
                }
            }
            "#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::InferredTypeViolatesBounds
        )),
        "Value.of(elements) must pick the vararg of(T... elements) \
             overload (whose T binds to the outer method's own element type), \
             not the fixed-arity of(T element) overload (whose T would \
             wrongly bind to the whole array type), got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a vararg method must remain arity-eligible even
/// when a call passes more individual elements than it has declared
/// parameters (`m.params.len() == arg_count`'s old exact-equality gate
/// missed every such call entirely) — *and*, once eligible, must lose a
/// JLS §15.12.2.5 most-specific comparison to a real fixed-arity
/// sibling declared alongside it, rather than winning purely because
/// its own unconstrained type parameter's implicit `Object` bound made
/// it "applicable" to almost any argument shape. Mirrors vavr's
/// `PriorityQueue.java`'s exact four-overload `of` family: two
/// self-bounded single/vararg factories and two unrelated
/// `Comparator`-taking siblings — `PriorityQueue.of(comparator,
/// element)` must resolve through the real `of(Comparator<? super T>,
/// T)` overload, not the unrelated `of(T... elements)` (whose own
/// unconstrained `T`, before this fix, accepted a `Comparator` argument
/// via the same "no bound means matches anything" gap).
#[test]
fn vararg_overload_does_not_lose_most_specific_comparison_to_an_unrelated_sibling() {
    let (mut db, sf) = TestDb::single_java(
        r#"interface Comparable<T> {}
            interface Comparator<T> {}
            class Value<T extends Comparable<? super T>> {
                static <T extends Comparable<? super T>> Value<T> of(T element) { return null; }
                static <T extends Comparable<? super T>> Value<T> of(T... elements) { return null; }
                static <T> Value<T> of(Comparator<? super T> comparator, T element) { return null; }
                static <T> Value<T> of(Comparator<? super T> comparator, T... elements) { return null; }
            }
            class Client {
                static <T> Value<T> make(Comparator<? super T> comparator, T element) {
                    return Value.of(comparator, element);
                }
            }
            "#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        diags.is_empty(),
        "Value.of(comparator, element) must resolve through the real \
             of(Comparator, T) overload, not the unrelated of(T... elements) \
             sibling, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test companion: the same four-overload family's genuine
/// direct-array-pass call (JLS §15.12.4.2, a *single* already-array-typed
/// argument forwarded to the vararg slot) must still resolve correctly —
/// verifies the arity-gated widening in the fix above (only reaching
/// *inside* a vararg's own `T[]` when more than one individual argument
/// is passed) does not regress the single-argument case this session's
/// earlier J10003 fix already covers.
#[test]
fn vararg_direct_array_pass_still_resolves_alongside_an_unrelated_comparator_sibling() {
    let (mut db, sf) = TestDb::single_java(
        r#"interface Comparable<T> {}
            interface Comparator<T> {}
            class Value<T extends Comparable<? super T>> {
                static <T extends Comparable<? super T>> Value<T> of(T element) { return null; }
                static <T extends Comparable<? super T>> Value<T> of(T... elements) { return null; }
                static <T> Value<T> of(Comparator<? super T> comparator, T element) { return null; }
                static <T> Value<T> of(Comparator<? super T> comparator, T... elements) { return null; }
            }
            class Client {
                static <T extends Comparable<? super T>> Value<T> make(T... elements) {
                    return Value.of(elements);
                }
            }
            "#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::InferredTypeViolatesBounds
        )),
        "Value.of(elements) (direct array pass) must still resolve \
             through of(T... elements), got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: an inference-conflict check comparing two
/// arguments' bindings for the same type parameter must skip an
/// argument whose own type carries an unresolved `Error` *nested*
/// inside it (not just a bare top-level `Error`) — vavr's
/// `LinkedHashSet.flatMap`-shaped false positive:
/// `foldLeft(LinkedHashMap.empty(), (tree, t) -> addAll(tree, ...))`,
/// where `LinkedHashMap.empty()`'s own unbound class type parameter
/// left its inferred type `LinkedHashMap<Error, Object>` — genuinely
/// uninformative, not a real constraint — which the check previously
/// still compared against the lambda's own (real) inferred type for
/// `foldLeft`'s type parameter, reporting a spurious
/// `IncompatibleInferenceBounds` between an uninformative binding and a
/// real one.
#[test]
fn inference_conflict_check_skips_an_argument_with_a_nested_error_type() {
    let (mut db, sf) = TestDb::single_java(
        r#"interface BiFunction<A, B, C> { C apply(A a, B b); }
            class LinkedHashMap<K, V> {
                static <K, V> LinkedHashMap<K, V> empty() { return null; }
            }
            interface Foldable<T> {
                default <U> U foldLeft(U zero, BiFunction<? super U, ? super T, ? extends U> f) {
                    return zero;
                }
            }
            class Client<T> implements Foldable<T> {
                static <K, V> LinkedHashMap<K, V> addAll(LinkedHashMap<K, V> tree, T t) {
                    return tree;
                }
                LinkedHashMap<Integer, Object> use() {
                    return foldLeft(LinkedHashMap.empty(), (tree, t) -> addAll(tree, t));
                }
            }
            "#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::IncompatibleInferenceBounds
        )),
        "an Error-tainted known argument (LinkedHashMap.empty()'s own \
             unbound type param) must not be compared as a genuine conflict \
             against the lambda's own real inferred type, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: an explicit `this.field` access must carry the
/// enclosing class's own type parameters symbolically, the same way a
/// bare (implicit-`this`) field access already does — vavr's
/// `FutureImpl<T>.toString()`-shaped false positive: `final
/// Option<Try<T>> value = this.value;` (an explicit `this.` is needed
/// only to disambiguate the field from a same-named local declared
/// right there). Before this fix, `Expr::This`'s own inferred type had
/// no type arguments at all (a raw type), so substituting the field's
/// declared type into that raw receiver had nothing to substitute
/// with and fell back to `Object`.
#[test]
fn explicit_this_field_access_keeps_the_enclosing_classs_own_type_parameter() {
    let (mut db, sf) = TestDb::single_java(
        r#"interface Option<T> {}
            interface Try<T> {}
            class Box<T> {
                private Option<Try<T>> value;
                Option<Try<T>> get() {
                    final Option<Try<T>> value = this.value;
                    return value;
                }
            }
            "#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::TypeMismatch)),
        "this.value must keep Box's own type parameter T, not collapse \
             to Object, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a method-reference qualifier must resolve a member
/// through its *whole* supertype chain, not just its own directly
/// declared members — vavr's `Euler08Test.largestProductOfConsecutives`
/// shape, `.map(Seq::product)` where `Seq` doesn't declare `product`
/// itself (only an ancestor interface does), and the closely related
/// `AbstractSortedSetTest` shape, `super::shouldThrow...` where the
/// referenced method is declared 4 hops above the immediate superclass.
/// Before this fix, a method reference only ever found a member when
/// its qualifier type declared it *directly*, falling back to a bare
/// `Object` type (no SAM match) whenever the member was only inherited.
#[test]
fn method_ref_qualifier_resolves_a_member_through_its_whole_supertype_chain() {
    let (mut db, sf) = TestDb::single_java(
        r#"interface IntFunction<T2> { int apply(T2 t); }
            interface Ancestor { int product(); }
            interface Seq extends Ancestor {}
            class Client {
                static void use() {
                    IntFunction<Seq> f = Seq::product;
                }
            }
            "#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        diags.is_empty(),
        "Seq::product must resolve through Ancestor (Seq's own \
             supertype, which actually declares product) since Seq doesn't \
             declare product itself, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a type parameter solvable from a *plain* argument
/// must reach a *later* callback argument's own pushed expected type
/// (design: "a type parameter solvable only from a callback argument",
/// Phase 1) — vavr's `VectorPropertyTest.assertAreEqual`-shaped false
/// positive: `<T extends Seq<?>, P> T assertAreEqual(T previousActual, P
/// param, Function2<T, P, T> actualProvider, Seq<?> expected)` called as
/// `assertAreEqual(actual, i, (a, p) -> a.slice(1, 2), expected)`. `T` is
/// solvable from `actual` (the first, plain argument) but is only useful
/// if that binding reaches `a`'s pushed expected type in the *third*
/// argument, a lambda — without Phase 1, `T` collapsed to `Error` before
/// any argument (plain or callback) was evaluated, so `a`'s type was
/// `Error` and `a.slice(...)` read as an unresolved method.
#[test]
fn type_param_solved_from_a_plain_argument_reaches_a_later_callback_arguments_expected_type() {
    let (mut db, sf) = TestDb::single_java(
        r#"interface Seq<T2> { Seq<T2> slice(int from, int to); }
            interface Function2<T1, T22, R> { R apply(T1 t1, T22 t2); }
            class Client {
                static <T extends Seq<?>, P> T assertAreEqual(
                    T previousActual, P param, Function2<T, P, T> actualProvider, Seq<?> expected
                ) {
                    return actualProvider.apply(previousActual, param);
                }
                static void use(Seq<Integer> actual, Seq<?> expected) {
                    assertAreEqual(actual, 1, (a, p) -> a.slice(1, 2), expected);
                }
            }
            "#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
        "T solved from the plain `actual` argument must reach the lambda \
             argument's own pushed expected type, so `a.slice(...)` resolves, \
             got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

#[test]
fn method_ref_on_a_bound_type_param_searches_every_bound() {
    let (mut db, sf) = TestDb::single_java(
        "class Client {
                <T extends A & B> void test(T t, G<?> g) {
                    Getter<T> unbound = T::m;
                    Supplier bound = t::m;
                    Supplier captured = g.get()::m;
                    var x = g.get();
                    Supplier projected = x::m;
                    choose(T::m);
                }
                <T> void choose(Getter<T> getter) {}
                void choose(Supplier supplier) {}
            }
            interface Getter<T> { int get(T t); }
            interface Supplier { int get(); }
            interface A {}
            interface B { int m(); }
            interface G<K extends A & B> { K get(); }",
    );
    db.seal_workspace();
    let db = db.db();
    let result = inference(db, func_loc(db, sf));
    let references = result.method_ref_resolutions();
    assert_eq!(references.len(), 5);
    let b = vlie_declaration_index::resolve_type_id(db, "", "B").unwrap();
    for (_, def) in references {
        let DefKind::Function(member) = def.kind else {
            panic!("expected a method");
        };
        assert_eq!(member.owner, b);
    }
    let client = vlie_declaration_index::resolve_type_id(db, "", "Client").unwrap();
    assert!(
        result.call_resolutions.iter().any(|(_, def)| {
            matches!(def.kind, DefKind::Function(m) if m.owner == client && m.index == 1)
        }),
        "T::m must select the one-parameter SAM"
    );
}

#[test]
fn method_ref_on_a_bound_type_param_keeps_the_symbolic_receiver() {
    let (mut db, sf) = TestDb::single_java(
        "class Client {
                <T extends A & B<T>> void test() { var ref = T::m; }
            }
            interface A {} interface B<X> { X m(); }",
    );
    db.seal_workspace();
    let db = db.db();
    let result = inference(db, func_loc(db, sf));
    let [(id, _)] = result.method_ref_resolutions() else {
        panic!("expected one resolved reference");
    };
    let ty = result.expr_types.get(*id).unwrap();
    let TypeKind::Function { params, ret, .. } = ty.kind(db) else {
        panic!("expected a function type");
    };
    let [receiver] = params.as_ref() else {
        panic!("expected a receiver");
    };
    assert!(matches!(
        receiver.kind(db),
        TypeKind::TypeParam { index: 0, .. }
    ));
    assert_eq!(receiver.kind(db), ret.kind(db));
    let body = function_body(db, func_loc(db, sf));
    let vlie_hir_queries::Expr::MethodRef {
        receiver: Some(path),
        ..
    } = body.body.exprs[*id]
    else {
        panic!("expected a path qualifier");
    };
    assert_eq!(result.expr_types.get(path), Some(*receiver));
}

#[test]
fn method_ref_on_a_bound_type_param_distinguishes_overloads_across_bounds() {
    let (mut db, sf) = TestDb::single_java(
        "class Client {
                <T extends A & B<Y>> void test(T t) {
                    Use<X> first = t::m;
                    Use<Y> second = t::m;
                    Use<Both> ambiguous = t::m;
                    Use<X> shared = t::same;
                }
            }
            interface Use<P> { void accept(P p); }
            interface X {} interface Y {} interface Both extends X, Y {}
            interface A { void m(X x); void same(X x); }
            interface B<P> { void m(P y); void same(X x); }",
    );
    db.seal_workspace();
    let db = db.db();
    let result = inference(db, func_loc(db, sf));
    let references = result.method_ref_resolutions();
    assert_eq!(references.len(), 3);
    let b = vlie_declaration_index::resolve_type_id(db, "", "B").unwrap();
    assert!(references.iter().any(|(_, def)| {
        matches!(def.kind, DefKind::Function(m) if m.owner == b && m.index == 0)
    }));
    let diagnostics = type_diagnostics(db, sf);
    assert_eq!(
        diagnostics.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [vlie_diagnostics::DiagnosticKind::MethodReferenceAmbiguous]
    );
}

/// Regression test: a chained call on the result of a method reached
/// through a *doubly-bounded* method type parameter (`V extends
/// Seq<U>`, `matrix: V`, `matrix.head()` returning `U`) must resolve
/// `head()`'s declared return type (`Seq<T>`'s own `T`) against the
/// bound's *own* type argument, not a bare unsubstituted placeholder —
/// otherwise the further chained call (`.size()`) on `U` (itself only
/// known through its own bound, `Seq<T>`) spuriously fails to resolve
/// (vavr's `Collections.transposeNonEmptyMatrix`-shaped false
/// positive: `matrix.head().size()`).
#[test]
fn chained_call_through_a_doubly_bounded_type_param_resolves_through_both_bounds() {
    let (mut db, sf) = TestDb::single_java(
        r#"interface Seq<T> {
                T head();
                int size();
            }
            class Client {
                static <T, U extends Seq<T>, V extends Seq<U>> int m(V matrix) {
                    return matrix.head().size();
                }
            }
            "#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::UnresolvedMethod
                | vlie_diagnostics::DiagnosticKind::NoApplicableOverload
        )),
        "a chained call through a doubly-bounded type parameter must resolve \
             through both bounds, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test (Phase 2 of the "type parameter solvable only from a
/// callback argument" design): a type parameter appearing only in a
/// callback lambda's declared *return* position (not its receiver, the
/// only shape Phase 1/the pre-existing `Postponed` mechanism covered)
/// must be solved from the lambda body's own concretely-inferred return
/// type — vavr's `MyMap.map`-shaped case: `<K2, V2> MyMap<K2, V2>
/// map(BiFunction<? super K, ? super V, Tuple2<K2, V2>> mapper)` called
/// with `map((k, v) -> Tuple.of(v, k))` as a bare statement expression
/// (no assignment or `return` — a declared-return-type context would
/// let the *pre-existing* expected-context fold solve this exact call
/// too, masking whether the new Phase 2 mechanism did anything at all).
/// Checked directly against the recorded `InferenceResult` (not via
/// diagnostics) since `Error` is deliberately permissive against every
/// other type — an assignment/argument-mismatch check would pass either
/// way and couldn't tell "solved correctly" apart from "silently
/// collapsed". `BiFunction` here is a real user-declared SAM interface
/// (not Kotlin's native function-type syntax), matching the shape a
/// Java call actually produces.
#[test]
fn type_param_solvable_only_from_a_callback_arguments_return_type() {
    let (mut db, sf) = TestDb::single_java(
        r#"interface BiFunction<A, B, C> { C apply(A a, B b); }
            class Tuple2<A, B> {}
            class Tuple {
                static <A, B> Tuple2<A, B> of(A a, B b) { return null; }
            }
            class Foo {}
            class Bar {}
            class MyMap<K2, V2> {
                static <K2, V2> MyMap<K2, V2> map(BiFunction<Foo, Bar, Tuple2<K2, V2>> mapper) {
                    return null;
                }
            }
            class Client {
                void use() {
                    MyMap.map((k, v) -> Tuple.of(v, k));
                }
            }
            "#,
    );
    db.seal_workspace();
    let func = func_loc_at(db.db(), sf, 6, 0);
    let result = inference(db.db(), func);
    assert!(
        result.diagnostics.is_empty(),
        "expected no diagnostics, got {:?}",
        result.diagnostics
    );
    let solved = result
        .expr_types
        .iter()
        .find_map(|(_, ty)| match ty.kind(db.db()) {
            TypeKind::Applied { base, args, .. } if args.len() == 2 => {
                let name = base.fqn(db.db()).class_path.last()?.to_string();
                (name == "MyMap").then_some(args)
            }
            _ => None,
        });
    let Some(args) = solved else {
        panic!("expected some expression typed as MyMap<_, _>");
    };
    // `Tuple.of(v, k)` with `v: Bar, k: Foo` (BiFunction's own apply(Foo,
    // Bar)) infers `Tuple2<Bar, Foo>` — K2 must solve to `Bar`, V2 to
    // `Foo`. Checked by class name (not just "is it Error") since a bare
    // `Postponed` marker left unsolved is *also* not `Error` — a weaker
    // check would pass even if the mechanism silently did nothing.
    for (label, arg, expected_name) in [
        ("K2", args[0].clone(), "Bar"),
        ("V2", args[1].clone(), "Foo"),
    ] {
        let t = match arg {
            vlie_type_model::TypeArg::Invariant(t)
            | vlie_type_model::TypeArg::Covariant(t)
            | vlie_type_model::TypeArg::Contravariant(t) => t,
            vlie_type_model::TypeArg::Star => panic!("{label} solved to a bare wildcard"),
        };
        let name = match t.kind(db.db()) {
            TypeKind::Applied { base, .. } => {
                base.fqn(db.db()).class_path.last().map(|s| s.to_string())
            }
            _ => None,
        };
        assert_eq!(
            name.as_deref(),
            Some(expected_name),
            "m.map((k, v) -> Tuple.of(v, k))'s own {label} must solve from \
                 the lambda body's own return type ({expected_name}), not \
                 collapse to Error or stay an unsolved Postponed marker for \
                 lack of any plain argument to bind from, got {:?}",
            t.kind(db.db())
        );
    }
}
