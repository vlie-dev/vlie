//! verdict: javac 27.0.1.1 reject h=c1ab4738093e49f8 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@10:46 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@15:43 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@21:22 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@29:22 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@36:46 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@42:18
// JLS 6.3.1: the right operand of `&&` sees what the left introduces when
// true, the right of `||` what it introduces when false, and `!` swaps the
// two. A binding used in the operand of the other polarity is out of scope.
class C {
    static int n(String v) { return 0; }
    static boolean e(String v) { return true; }

    boolean and(Object o) {
        return !(o instanceof String s) && e(s);
//~^ J06004 pattern-in-operand-of-wrong-polarity
    }

    boolean or(Object o) {
        return o instanceof String s || e(s);
//~^ J06004 pattern-in-operand-of-wrong-polarity
    }

    int negatedThen(Object o) {
        if (!(o instanceof String s)) {
            return n(s);
//~^ J06004 pattern-in-operand-of-wrong-polarity
        }
        return 0;
    }

    int orThen(Object o, boolean x) {
        if (!(o instanceof String s) || x) {
            return n(s);
//~^ J06004 pattern-in-operand-of-wrong-polarity
        }
        return 0;
    }

    int conditional(Object o) {
        return o instanceof String s ? 0 : n(s);
//~^ J06004 pattern-in-operand-of-wrong-polarity
    }

    int afterConditional(Object o) {
        int r = o instanceof String s ? 1 : 0;
        return n(s);
//~^ J06004 pattern-in-operand-of-wrong-polarity
    }
}
