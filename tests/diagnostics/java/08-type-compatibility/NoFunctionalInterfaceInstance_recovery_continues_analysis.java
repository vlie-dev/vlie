//! verdict: javac 27.0.1.1 reject h=db57940a7cafb7e2 compiler.err.prob.found.req(compiler.misc.no.suitable.functional.intf.inst,-)@5:21 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@7:21
class NoFunctionalInterfaceInstanceRecovery {
    interface Sink<X extends Number> { void take(X x); }
    void f() {
        Sink<?> s = (String x) -> {};
//                  ^ J08028 recovery-continues-analysis
        int after = "bad";
//                  ^ J08001
    }
}
