//! verdict: javac 27.0.1.1 reject h=ff593b3ef54dd00d compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@12:18 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@20:18 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@30:18
// JLS 6.3.2.2: `if (!(o instanceof String s)) S` introduces `s` after the
// statement only when S can't complete normally (JLS 14.22). Here S can, and
// so can the then branch of a positive test, so neither `s` is in scope.
class C {
    static int n(String v) { return 0; }

    int negated(Object o) {
        if (!(o instanceof String s)) {
            o = null;
        }
        return n(s);
//~^ J06004 pattern-after-if-completing-normally
    }

    int positive(Object o) {
        if (o instanceof String s) {
            return 1;
        }
        return n(s);
//~^ J06004 pattern-after-if-completing-normally
    }

    int bothBranchesComplete(Object o) {
        if (o instanceof String s) {
            o = null;
        } else {
            o = null;
        }
        return n(s);
//~^ J06004 pattern-after-if-completing-normally
    }
}
