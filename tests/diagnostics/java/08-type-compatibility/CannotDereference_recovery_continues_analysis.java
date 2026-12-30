//! verdict: javac 27.0.1.1 reject h=23a24e169264049b compiler.err.cant.deref@4:10 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@6:21
class CannotDereferenceRecovery {
    void f(int x) {
        x.toString();
//      ^ J08003 recovery-continues-analysis
        int after = "bad";
//                  ^ J08001
    }
}
