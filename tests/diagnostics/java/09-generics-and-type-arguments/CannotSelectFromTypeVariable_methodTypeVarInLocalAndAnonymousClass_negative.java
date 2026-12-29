//! tests: J09001 method-type-var-selected-in-local-and-anonymous-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=09bfa640848b2611
class Base {
    static class Z {}
}
class C {
    <T extends Base> void m() {
        Object o = new Object() {
            T.Z z;
        };
        class L {
            T.Z w;
        }
    }
}
