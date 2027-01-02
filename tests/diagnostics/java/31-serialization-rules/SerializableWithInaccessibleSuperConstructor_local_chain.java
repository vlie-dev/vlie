//! tests: J31013 local-private-super-constructor
//! tests: J31013 local-inner-super-constructor
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=95f1c301dd293de5 compiler.warn.serializable.missing.access.no.arg.ctor@9:9 compiler.warn.serializable.missing.access.no.arg.ctor@13:9 compiler.warn.serializable.missing.access.no.arg.ctor@18:9
import java.io.Serializable;
class Host {
    void f() {
        class Base { private Base() {} }
        class Local extends Base implements Serializable {
//~^ J31013 local-private-super-constructor
            private static final long serialVersionUID = 1;
        }
        class Leaf extends Local {
//~^ J31013 local-private-super-constructor
            private static final long serialVersionUID = 1;
        }
        class Outer { class Inner {} static class Nested {} }
        class A extends Outer.Inner implements Serializable {
//~^ J31013 local-inner-super-constructor
            private static final long serialVersionUID = 1;
            A(Outer outer) { outer.super(); }
        }
        class B extends Outer.Nested implements Serializable {
            private static final long serialVersionUID = 1;
        }
        class Plain {}
        class C extends Plain implements Serializable {
            private static final long serialVersionUID = 1;
        }
    }
}
