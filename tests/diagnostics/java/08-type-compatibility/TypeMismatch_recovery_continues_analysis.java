//! verdict: javac 27.0.1.1 reject h=8374020821a147f0 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@4:17 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@6:17
class TypeMismatchRecovery {
    void f() {
        int a = "first";
//              ^ J08001 recovery-continues-analysis
        int b = "second";
//              ^ J08001
    }
}
