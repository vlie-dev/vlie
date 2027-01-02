//! verdict: javac 27.0.1.1 reject h=2e78854529a4fb7f compiler.err.name.clash.same.erasure@6:33 compiler.err.name.clash.same.erasure@13:55
// A type variable bounded by String erases to the implicit parameter
// but is a different value parameter type.
enum E {
    ONE;
    static <T extends String> E valueOf(T x) { return null; }
//~^ J13009 generic-implicit-enum-erasure
}
class C {
    void m() {
        enum Local {
            ONE;
            static <T extends java.lang.String> Local valueOf(T x) { return null; }
//~^ J13009 generic-implicit-local-enum-erasure
        }
    }
}
