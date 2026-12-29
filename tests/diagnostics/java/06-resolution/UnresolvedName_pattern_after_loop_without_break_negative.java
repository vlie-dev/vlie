//! tests: J06004 pattern-after-loop-without-break
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9265671cbd138766
// JLS 6.3.2.3 to 6.3.2.5: a loop with no reachable `break` to itself
// introduces its condition's when-false bindings after it. A `break` that
// targets an inner loop, or one a constant condition or a `return` makes
// unreachable, doesn't count; the body sees the when-true bindings.
class C {
    static final boolean T = true;

    int whileLoop(Object o) {
        while (!(o instanceof String s)) {
            o = "";
        }
        return s.length();
    }

    int constantReturn(Object o) {
        while (!(o instanceof String s)) {
            if (T) return 0;
        }
        return s.length();
    }

    int innerBreak(Object o, boolean x) {
        while (!(o instanceof String s)) {
            while (x) {
                break;
            }
            o = "";
        }
        return s.length();
    }

    int unreachableBreak(Object o) {
        while (!(o instanceof String s)) {
            while (true) {
            }
        }
        return s.length();
    }

    int labeled(Object o) {
        L: while (!(o instanceof String s)) {
            o = "";
        }
        return s.length();
    }

    int doLoop(Object o) {
        do {
            o = "";
        } while (!(o instanceof String s));
        return s.length();
    }

    int forLoop(Object o) {
        for (; !(o instanceof String s); ) {
            o = "";
        }
        return s.length();
    }

    int whileBody(Object o) {
        while (o instanceof String s) {
            return s.length();
        }
        return 0;
    }

    int forBodyAndUpdate(Object o) {
        for (; o instanceof String s; o = s.trim()) {
            return s.length();
        }
        return 0;
    }
}
