//! tests: J13023 local-method
//! tests: J13023 anonymous-method
//! tests: J13023 inherited-local-method
//! tests: J13023 record-method
//! tests: J13023 enum-constant-method
//! verdict: javac 27.0.1.1 reject h=0d39b96b6f8ce3a2 compiler.err.name.clash.same.erasure.no.override@14:25 compiler.err.name.clash.same.erasure.no.override@18:25 compiler.err.name.clash.same.erasure.no.override@23:18 compiler.err.name.clash.same.erasure.no.override@29:17 compiler.err.name.clash.same.erasure.no.override@34:21
class Box<T> {}
class X {}
class Y {}
interface Base { default void m(Box<X> x) {} }
class P {
    void f() {
        class Local implements Base {
            public void m(Box<Y> y) {}
//~^ J13023 local-method
        }
        Object other = new Base() {
            public void m(Box<Y> y) {}
//~^ J13023 anonymous-method
        };
        class LocalBase { void m(Box<X> x) {} }
        class LocalChild extends LocalBase {
            void m(Box<Y> y) {}
//~^ J13023 inherited-local-method
        }
    }
}
record R(int x) implements Base {
    public void m(Box<Y> y) {}
//~^ J13023 record-method
}
enum E implements Base {
    A {
        public void m(Box<Y> y) {}
//~^ J13023 enum-constant-method
    };
}
