//! verdict: javac 27.0.1.1 reject h=f0c19bcbf9f67014 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@8:16 compiler.err.void.not.allowed.here@9:27
/** JLS 14.10: a condition is `boolean` or `Boolean`, and a message has a value. */
class T {
    static void log() {}
    void check(int n, Boolean b, String message) {
        assert b : n;
        assert n > 0 : message;
        assert n; //~ J08001
        assert n > 0 : log(); //~ J01072
    }
}
