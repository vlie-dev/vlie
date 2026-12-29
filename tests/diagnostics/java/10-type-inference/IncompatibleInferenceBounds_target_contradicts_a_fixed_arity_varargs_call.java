//! tests: J10002 target-contradicts-a-fixed-arity-varargs-call
//! verdict: javac 27.0.1.1 reject h=6e6a901f2d7c709a compiler.err.prob.found.req(compiler.misc.incompatible.bounds,-)@12:22 compiler.warn.inexact.non-varargs.call@13:27 compiler.err.prob.found.req(compiler.misc.incompatible.bounds,-)@17:40 compiler.warn.inexact.non-varargs.call@18:45
// A generic variable-arity method applied by fixed arity with a `null`
// last argument applies, so its target's contradiction is its inference
// failure, and javac checks nothing else of an invocation whose inference
// failed: no inexact-argument warning beside it. The same call that infers
// gets the warning.
class FixedArityVarargs {
    static <T> T m(T t, Object... xs) { return t; }

    void bare() {
        Integer i = m("s", null); //~ J10002 target-contradicts-a-fixed-arity-varargs-call
        Object o = m("s", null); //~ J11008 checked-after-the-call-infers
    }

    void qualified() {
        Integer i = FixedArityVarargs.m("s", null); //~ J10002 target-contradicts-a-fixed-arity-varargs-call
        Object o = FixedArityVarargs.m("s", null); //~ J11008 checked-after-the-call-infers
    }
}
