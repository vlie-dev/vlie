//! tests: J11003 enum-implicit-value-of-shadowed-string
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b602b6ed22ecc473
enum E {
    ONE;
    static class String {}
    static E valueOf(String value) { return null; }
}
class Use {
    void m(java.lang.String builtin, E.String shadowed) {
        E a = E.valueOf(builtin);
        E b = E.valueOf(shadowed);
        E[] c = E.values();
        enum Local {
            ONE;
            static class String {}
            static Local valueOf(String value) { return null; }
        }
        Local d = Local.valueOf(builtin);
        Local.String other = null;
        Local e = Local.valueOf(other);
        Local[] f = Local.values();
    }
}
