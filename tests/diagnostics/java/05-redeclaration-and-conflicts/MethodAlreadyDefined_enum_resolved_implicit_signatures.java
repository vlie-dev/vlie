//! verdict: javac 27.0.1.1 reject h=7ef19408c7380f00 compiler.err.already.defined(-,kindname.method)@8:18 compiler.err.already.defined(-,kindname.method)@10:20 compiler.err.already.defined(-,kindname.method)@19:30 compiler.err.already.defined(-,kindname.method)@21:32
// The implicit methods have fixed value parameter types even when
// the written method has its own unused type parameter.
enum E {
    ONE;
    static class String {}
    static E valueOf(String x) { return null; }
    static <T> E valueOf(java.lang.String x) { return null; }
//~^ J05007 enum-resolved-implicit-parameter
    static <T> E[] values() { return null; }
//~^ J05007 enum-generic-implicit-values
}
class C {
    void m() {
        enum Local {
            ONE;
            static class String {}
            static Local valueOf(String x) { return null; }
            static <T> Local valueOf(java.lang.String x) { return null; }
//~^ J05007 local-enum-resolved-implicit-parameter
            static <T> Local[] values() { return null; }
//~^ J05007 local-enum-generic-implicit-values
        }
    }
}
