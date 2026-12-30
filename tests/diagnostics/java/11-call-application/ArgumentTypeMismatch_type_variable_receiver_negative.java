//! tests: J11003 type-variable-receiver-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ecebd62c1c8b2afe
// Near miss: a receiver typed by a type variable takes each argument its
// bound's member takes (JLS 4.4, 4.9), a raw bound's member erased (JLS 4.8),
// and a bound written with the method's own type variables substitutes them.
import java.util.Map;

class Box<T extends CharSequence> {
    <U extends T> void put(U u) {}

    <U extends T> U get() {
        return null;
    }

    void plain(T t) {}
}

@SuppressWarnings({"rawtypes", "unchecked"})
class Use {
    <B extends Box<String>> void parameterized(B b) {
        b.plain("x");
        b.put("y");
    }

    <B extends Box> void raw(B b) {
        b.put("x");
        b.plain(new StringBuilder());
        CharSequence c = b.get();
    }

    <B extends Box & Runnable> void intersection(B b) {
        b.put("x");
        b.run();
    }

    <K, V, M extends Map<K, V>> void map(M m, K k, V v) {
        m.put(k, v);
        V got = m.get(k);
    }
}
