//! verdict: javac 27.0.1.1 reject h=2c9dd1db0cf012fc compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@16:18 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@27:18 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@36:18
// JLS 14.22 decides whether the then branch can complete normally: a `try`
// whose `catch` completes, a `switch` with no `default` and a labeled
// statement a `break` leaves can, so the binding stays out of scope after
// the `if`.
class C {
    static int n(String v) { return 0; }

    int tryCatch(Object o) {
        if (!(o instanceof String s)) {
            try {
                return 0;
            } catch (RuntimeException e) {
            }
        }
        return n(s);
//~^ J06004 pattern-after-compound-statement-completing-normally
    }

    int switchWithoutDefault(Object o) {
        if (!(o instanceof String s)) {
            switch (o.hashCode()) {
                case 1:
                    return 0;
            }
        }
        return n(s);
//~^ J06004 pattern-after-compound-statement-completing-normally
    }

    int labeledIf(Object o, boolean x) {
        L: if (!(o instanceof String s)) {
            if (x) break L;
            return 0;
        }
        return n(s);
//~^ J06004 pattern-after-compound-statement-completing-normally
    }
}
