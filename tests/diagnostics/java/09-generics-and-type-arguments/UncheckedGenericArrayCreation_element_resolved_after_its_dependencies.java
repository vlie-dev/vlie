//! tests: J09016 element-resolved-after-its-dependencies
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=0421ee48475bc477 compiler.warn.unchecked.generic.array.creation@23:24
final class Pair<A, B> implements Comparable<Pair<A, B>> {
    public int compareTo(Pair<A, B> other) {
        return 0;
    }

    static <A, B> Pair<A, B> of(A a, B b) {
        return null;
    }
}

final class Queue<T> {
    @SuppressWarnings("unchecked")
    static <T extends Comparable<? super T>> Queue<T> of(T... elements) {
        return null;
    }
}

class Probe {
    Object queue() {
        return Queue.of(Pair.of(1, "a"), Pair.of(2, "b"));
//                     ^ J09016 element-resolved-after-its-dependencies
    }
}
