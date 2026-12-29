//! tests: J10001 constructor-names-member-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=951962f7aeb500ca
class Outer<K, V> {
    interface Weigher<K, V> {}

    static final class Async<K, V> implements Weigher<K, V> {
        Async(Weigher<K, V> delegate) {}
    }

    <P, Q> Object wrap(Weigher<P, Q> delegate) {
        return new Async<>(delegate);
    }

    <K1 extends K, V1 extends V> Object bounded(Weigher<K1, V1> delegate) {
        return new Async<>(delegate);
    }
}

class Elsewhere {
    <P, Q> Object wrap(Outer.Weigher<P, Q> delegate) {
        return new Outer.Async<>(delegate);
    }
}
