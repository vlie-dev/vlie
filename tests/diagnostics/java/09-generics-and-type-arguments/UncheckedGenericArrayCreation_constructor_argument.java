//! tests: J09016 call-in-constructor-argument
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=9a7b04bb73884f2f compiler.warn.unchecked.generic.array.creation@32:24 compiler.warn.unchecked.generic.array.creation@38:25 compiler.warn.unchecked.generic.array.creation@40:22 compiler.warn.unchecked.generic.array.creation@42:23 compiler.warn.unchecked.generic.array.creation@42:36
import java.util.Collection;
import java.util.HashSet;
import java.util.List;

class Holder<V> {
    V v0() { return null; }

    @SuppressWarnings("unchecked")
    static <E> HashSet<E> setOf(E... elements) { return null; }

    static class Target {
        Target(Collection<?> c, String name) {}
    }

    static class Any {
        Any(Object o) {}
    }

    static class Many {
        Many(Collection<?>... cs) {}
    }

    static class Base {
        Base(Object o) {}
    }

    static class Sub extends Base {
        Sub(List<String> a) {
            super(setOf(a));
            //~^ J09016 call-in-constructor-argument
        }
    }

    void run(List<String> a) {
        new Target(setOf(v0()), "x");
        //~^ J09016 call-in-constructor-argument
        new Any(setOf(a, a));
        //~^ J09016 call-in-constructor-argument
        new Many(setOf(v0()), setOf(a));
        //~^ J09016 call-in-constructor-argument
        //~^^ J09016 call-in-constructor-argument
    }
}
