//! tests: J11003 enum-fixed-class-identity
//! expect: none
//! verdict: javac 27.0.1.1 accept h=acd13ff08ecf0dc4
interface Parent { class E {} }
enum E implements Parent {
    ONE;
    static class java { static class lang { static class String {} } }
    static E valueOf(java.lang.String x) { return null; }
}
class Use {
    void m(java.lang.String builtin, E.java.lang.String shadowed) {
        E a = E.valueOf(builtin);
        E[] b = E.values();
        Parent.E c = E.valueOf(shadowed);
        enum Local {
            ONE;
            static class java { static class lang { static class String {} } }
            static Local valueOf(java.lang.String x) { return ONE; }
        }
        Local d = Local.valueOf(builtin);
        Local.java.lang.String other = null;
        Local e = Local.valueOf(other);
        Local[] f = Local.values();
    }
}
