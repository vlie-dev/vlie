//! verdict: javac 27.0.1.1 reject h=fb98b191ca34a6f3 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@4:20 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@6:21
class UnexpectedTypeRecovery {
    void f() {
        Object o = String;
//                 ^ J08006 recovery-continues-analysis
        int after = "bad";
//                  ^ J08001
    }
}
