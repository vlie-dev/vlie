//! tests: J09016 reifiable-call-in-constructor-argument
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=8715ab1af7ee4ef5
import java.util.Collection;
import java.util.HashSet;

class Holder {
    @SuppressWarnings("unchecked")
    static <E> HashSet<E> setOf(E... elements) { return null; }

    @SafeVarargs
    static <E> HashSet<E> trusted(E... elements) { return null; }

    static class Target {
        Target(Collection<?> c, String name) {}
    }

    <T> void run(T t) {
        new Target(setOf("a", "b"), "x");
        new Target(setOf(1), "y");
        new Target(trusted(t), "z");
    }
}
