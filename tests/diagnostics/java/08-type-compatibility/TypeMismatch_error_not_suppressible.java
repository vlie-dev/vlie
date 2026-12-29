//! verdict: javac 27.0.1.1 reject h=14a44d907d2fc747 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@5:17
class A {
    @SuppressWarnings("J08001")
    void m() {
        int x = "text";
//              ^^^^^^ J08001 error-not-suppressible
    }
}
