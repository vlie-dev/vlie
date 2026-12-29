//! tests: J08022 intersection-of-one-method
//! expect: none
//! verdict: javac 27.0.1.1 accept h=930099522d582b27
// The abstract methods of an intersection's components are one method of the
// notional interface that extends them all when they have one name and
// override-equivalent signatures, so `E & D`, each with a `void test()`, and
// `D & Named` with `Named`'s `void test()` from a generic superinterface are
// functional (JLS 9.9, REQ-6886).
class Targets {
    interface D {
        void test();
    }

    interface E {
        void test();
    }

    interface Generic<T> {
        void test();
    }

    interface Named extends Generic<String> {}

    void use() {
        D d = (E & D) () -> {};
        D n = (D & Named) () -> {};
        d.test();
        n.test();
    }
}
