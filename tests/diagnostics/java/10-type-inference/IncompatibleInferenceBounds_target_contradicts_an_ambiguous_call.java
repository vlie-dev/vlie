//! tests: J10002 target-contradicts-an-ambiguous-call
//! verdict: javac 27.0.1.1 reject h=d629e402436ee15d compiler.err.ref.ambiguous@16:20 compiler.err.prob.found.req(compiler.misc.incompatible.bounds,-)@16:21
// An ambiguous call still has methods that apply: javac reports the
// ambiguity and then infers the first of them against the target, whose
// contradiction is its inference failure.
class AmbiguousTarget {
    interface I {}
    interface J {}
    static class K implements I, J {}

    static <T extends I> T m(T t, I i) { return t; }
    static <T extends J> T m(T t, J j) { return t; }

    void f() {
//~v J11006 ambiguous-call-beside-a-target-contradiction
        String s = m(new K(), new K()); //~ J10002 target-contradicts-an-ambiguous-call
    }
}
