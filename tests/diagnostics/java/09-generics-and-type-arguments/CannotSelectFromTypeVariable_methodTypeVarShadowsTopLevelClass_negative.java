//! tests: J09001 method-type-var-shadows-same-named-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=91ccf6298bef3e21
class Base {
    static class Z {}
}
class T {}
class C {
    <T extends Base> void m() {
        T.Z z = null;
    }
}
