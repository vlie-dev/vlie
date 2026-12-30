//! tests: J09016 call-joined-under-overloaded-call
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=2671b2cc3db39fa7 compiler.warn.unchecked.varargs.non.reifiable.type@9:43 compiler.warn.unchecked.generic.array.creation@31:68 compiler.warn.unchecked.generic.array.creation@33:37
import java.util.Collections;
import java.util.HashSet;
import java.util.List;

class Sets {
    static <E> HashSet<E> newHashSet(E... elements) {
//                                        ^ J09015
        return null;
    }
}

class Tester<K, V> {
    K k0() {
        return null;
    }

    V v0() {
        return null;
    }

    static void assertEquals(Object expected, Object actual) {}

    static void assertEquals(long expected, long actual) {}

    static void assertEquals(String message, Object actual) {}

    void m(Object actual, List<String> names) {
        assertEquals(Collections.singletonMap(k0(), Sets.newHashSet(v0(), v0())), actual);
//                                                                 ^ J09016 call-joined-under-overloaded-call
        assertEquals(Sets.newHashSet(v0()), actual);
//                                  ^ J09016 call-joined-under-overloaded-call
        assertEquals(Collections.singletonMap(k0(), Sets.newHashSet("a", "b")), actual);
        assertEquals(Collections.singletonMap(k0(), names), actual);
    }
}
