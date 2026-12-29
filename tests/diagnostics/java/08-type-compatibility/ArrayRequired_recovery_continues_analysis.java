//! verdict: javac 27.0.1.1 reject h=45b50081d970bcad compiler.err.array.req.but.found@4:21 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@6:21
class ArrayRequiredRecovery {
    void f(int x) {
        int elem = x[0];
//                 ^ J08004 recovery-continues-analysis
        int after = "bad";
//                  ^ J08001
    }
}
