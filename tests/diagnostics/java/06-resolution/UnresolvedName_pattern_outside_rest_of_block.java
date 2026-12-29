//! verdict: javac 27.0.1.1 reject h=e5ac547f10cf1dee compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@10:19 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@20:18 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@26:18 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@32:15 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@43:26
// JLS 6.3.2: a statement introduces a binding into the statements after it
// in its own block, and nowhere else: not before it, not after the block, not
// after an enclosing statement, not in the body of a `do` before the
// condition runs, and not in the switch group a group falls into.
class C {
    static int n(String v) { return 0; }

    int beforeTheTest(Object o) {
        int k = n(s);
//~^ J06004 pattern-outside-rest-of-block
        if (!(o instanceof String s)) return 0;
        return k;
    }

    int afterTheBlock(Object o) {
        {
            if (!(o instanceof String s)) return 0;
        }
        return n(s);
//~^ J06004 pattern-outside-rest-of-block
    }

    int afterAnEnclosingIf(Object o, boolean x) {
        if (x) if (!(o instanceof String s)) return 0;
        return n(s);
//~^ J06004 pattern-outside-rest-of-block
    }

    int doBody(Object o) {
        do {
            n(s);
//~^ J06004 pattern-outside-rest-of-block
        } while (!(o instanceof String s));
        return 0;
    }

    int nextSwitchGroup(Object o, int k) {
        switch (k) {
            case 1:
                if (!(o instanceof String s)) return 0;
            case 2:
                return n(s);
//~^ J06004 pattern-outside-rest-of-block
            default:
                return 0;
        }
    }
}
