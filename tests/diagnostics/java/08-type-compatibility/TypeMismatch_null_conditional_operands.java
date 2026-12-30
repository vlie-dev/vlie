//! tests: J08001 conditional-of-nulls-to-primitive
//! verdict: javac 27.0.1.1 reject h=48da7bb2bd26d44d compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@11:18
// JLS 15.25: `b ? v : null` has the boxed type of `v`, which unboxes, and
// `b ? null : null` has the null type, which doesn't.
class A {
    long boxed(boolean b, long v) {
        return b ? v : null;
    }

    int nulls(boolean b) {
        return b ? null : null;
        //~^ J08001 conditional-of-nulls-to-primitive
    }
}
