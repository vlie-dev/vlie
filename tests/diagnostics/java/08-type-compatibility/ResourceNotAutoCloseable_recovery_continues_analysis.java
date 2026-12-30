//! verdict: javac 27.0.1.1 reject h=3c049c3973bea1f5 compiler.err.prob.found.req(compiler.misc.try.not.applicable.to.type,-)@4:21 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@6:21
class ResourceNotAutoCloseableRecovery {
    void f() {
        try (String s = "") {}
//                  ^ J08015 recovery-continues-analysis
        int after = "bad";
//                  ^ J08001
    }
}
