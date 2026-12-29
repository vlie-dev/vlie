//! verdict: javac 27.0.1.1 reject h=1d5b6a685d7aa42e compiler.err.type.found.req(compiler.misc.type.req.ref,-)@4:9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@6:21
class ReferenceTypeRequiredRecovery {
    void f(int x) {
        synchronized (x) {}
//                    ^ J08011 recovery-continues-analysis
        int after = "bad";
//                  ^ J08001
    }
}
