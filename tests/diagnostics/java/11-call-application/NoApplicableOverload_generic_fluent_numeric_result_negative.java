//! release: 8
//! options: -Xlint:-options
//! expect: none
//! tests: J11002 generic-fluent-numeric-result
//! from: querydsl AbstractJPATest.case2 and case3
//! verdict: javac 27.0.1.1 accept h=c53e96fa667fc1f5
// ===== file: Library.java =====
// MODULE: :library
interface Value<T> {}
abstract class ComparableValue<T extends Comparable<?>> implements Value<T> {}
abstract class NumericValue<T extends Number & Comparable<?>> implements Value<T> {
    abstract <N extends Number & Comparable<N>> NumericValue<T> scale(N factor);
    abstract <N extends Number & Comparable<?>> NumericValue<T> scale(Value<N> factor);
}

interface Path<T> extends Value<T> {}
abstract class NumericPath<T extends Number & Comparable<?>>
        extends NumericValue<T> implements Path<T> {}

class Builder {
    static Start begin(boolean condition) { return null; }

    static class Start {
        <T> Branch<T, Value<T>> choose(Value<T> value) { return null; }
        <T> Branch<T, Value<T>> choose(T value) { return null; }
        <T extends Comparable<?>> Branch<T, ComparableValue<T>> choose(T value) {
            return null;
        }
        <T extends Number & Comparable<?>> Branch<T, NumericValue<T>> choose(NumericValue<T> value) {
            return null;
        }
        <T extends Number & Comparable<?>> Branch<T, NumericValue<T>> choose(T value) {
            return null;
        }
    }

    static class Branch<T, R extends Value<T>> {
        R finish(T fallback) { return null; }
        R finish(Value<T> fallback) { return null; }
        Followup<T, R> next(boolean condition) { return null; }
    }

    static class Followup<T, R extends Value<T>> {
        Branch<T, R> choose(T value) { return null; }
        Branch<T, R> choose(Value<T> value) { return null; }
    }
}

interface Fetch<T, Q extends Fetch<T, Q>> {
    java.util.List<T> collect();
    <U> Fetch<U, ?> select(Value<U> value);
    Fetch<Object[], ?> select(Value<?>... values);
}

interface Query<T> extends Fetch<T, Query<T>> {
    Query<T> from(NumericPath<?>... paths);
    <U> Query<U> select(Value<U> value);
    Query<Object[]> select(Value<?>... values);
}
// ===== file: Use.java =====
// MODULE: :client -> :library
class Use {
    void verify(Object expected, Object actual) {}
    void verify(long expected, long actual) {}

    void severalBranches(Query<?> query, NumericPath<Integer> key) {
        verify(java.util.Arrays.asList(4, 4), query.from(key)
                .select(Builder.begin(true).choose(key.scale(2))
                        .next(false).choose(key.scale(3))
                        .finish(4)).collect());
    }

    void oneBranch(Query<?> query, NumericPath<Integer> key, NumericPath<Integer> count) {
        verify(java.util.Arrays.asList(4, 4), query.from(key)
                .select(Builder.begin(true).choose(key.scale(count))
                        .finish(4)).collect());
    }

    NumericValue<Integer> typedFallback(NumericPath<Integer> key) {
        return Builder.begin(true).choose(key.scale(2)).finish(key);
    }
}
