//! tests: J08019 missing-lambda-body
//! verdict: javac 25.0.5 reject h=cf4ee35043002329 compiler.err.illegal.start.of.expr@5:28 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@6:21
class A {
    void m() {
        Runnable r = () -> ; //~ J01008 recovery
        int later = "text"; //~ J08001
    }
}
