//! verdict: javac 27.0.1.1 reject h=b9470b2a6f5bd1af compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@11:22
// JLS 6.3.2.2: a positive test introduces its binding into the then branch
// only, so the else branch can't see it.
class C {
    static int n(String v) { return 0; }

    int f(Object o) {
        if (o instanceof String s) {
            return 1;
        } else {
            return n(s);
//~^ J06004 pattern-in-else-of-positive-test
        }
    }
}
