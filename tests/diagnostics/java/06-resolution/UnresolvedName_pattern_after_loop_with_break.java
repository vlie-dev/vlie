//! verdict: javac 27.0.1.1 reject h=218031f40c04ec2d compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@13:18 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@22:18 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@31:18 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@40:18
// JLS 6.3.2.3 to 6.3.2.5: a loop introduces what its condition introduces
// when false only when no reachable `break` targets the loop, because a
// `break` leaves the loop with the condition unchecked.
class C {
    static int n(String v) { return 0; }

    int whileLoop(Object o, boolean x) {
        while (!(o instanceof String s)) {
            if (x) break;
            o = "";
        }
        return n(s);
//~^ J06004 pattern-after-loop-with-break
    }

    int doLoop(Object o, boolean x) {
        do {
            if (x) break;
            o = "";
        } while (!(o instanceof String s));
        return n(s);
//~^ J06004 pattern-after-loop-with-break
    }

    int forLoop(Object o, boolean x) {
        for (; !(o instanceof String s); ) {
            if (x) break;
            o = "";
        }
        return n(s);
//~^ J06004 pattern-after-loop-with-break
    }

    int labeledBreak(Object o, boolean x) {
        L: while (!(o instanceof String s)) {
            if (x) break L;
            o = "";
        }
        return n(s);
//~^ J06004 pattern-after-loop-with-break
    }
}
