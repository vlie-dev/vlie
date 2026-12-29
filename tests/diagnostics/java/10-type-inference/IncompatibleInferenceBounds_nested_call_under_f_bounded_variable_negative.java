//! tests: J10002 nested-call-under-f-bounded-variable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c65b433b23cc4bbc
// A generic call passed where an F-bounded `T extends Comparable<? super T>`
// is expected solves with the enclosing call (JLS 18.5.2): `pair(1, "a")`'s
// variables and `T` meet through `Pair`'s `Comparable<Pair<A, B>>`, and a
// variable fixed to another one reads through it (vavr's
// `TreeSet.of(Tuple.of(1, "a"), Tuple.of(2, "b"))`).
class FBounded {
    static final class Pair<A, B> implements Comparable<Pair<A, B>> {
        public int compareTo(Pair<A, B> o) {
            return 0;
        }
    }

    static <A, B> Pair<A, B> pair(A a, B b) {
        return null;
    }

    static final class Sorted<T> {}

    static <T extends Comparable<? super T>> Sorted<T> one(T value) {
        return null;
    }

    @SafeVarargs
    static <T extends Comparable<? super T>> Sorted<T> of(T... values) {
        return null;
    }

    Object single() {
        return one(pair(1, "a"));
    }

    Sorted<Pair<Integer, String>> typed() {
        return of(pair(1, "a"), pair(2, "b"));
    }

    Sorted<Pair<Number, String>> widened() {
        return one(pair(1, "a"));
    }
}
