//! verdict: javac 27.0.1.1 reject h=f068ebeba9874240 compiler.err.prob.found.req(compiler.misc.bad.intersection.target.for.functional.expr,-)@4:40 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@6:21
class IntersectionTargetComponentNotInterfaceRecovery {
    void f() {
        Object o = (String & Runnable) () -> {};
//                                     ^ J08025 recovery-continues-analysis
        int after = "bad";
//                  ^ J08001
    }
}
