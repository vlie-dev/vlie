//! tests: J06004 pattern-after-abrupt-compound-statement
//! expect: none
//! verdict: javac 27.0.1.1 accept h=78532ccbd2ba4f77
// JLS 14.22 for the statements a then branch can end in: a `try` whose
// block and every `catch` can't complete normally, a `synchronized` block
// that returns, a `switch` with a `default` every group of which returns or
// throws, and a `while (true)` with no `break` all can't complete normally,
// so the binding is in scope after the `if`.
class C {
    static final boolean T = true;

    int tryFinally(Object o) {
        if (!(o instanceof String s)) {
            try {
                return 0;
            } finally {
            }
        }
        return s.length();
    }

    int synchronizedBlock(Object o) {
        if (!(o instanceof String s)) {
            synchronized (this) {
                return 0;
            }
        }
        return s.length();
    }

    int switchWithDefault(Object o) {
        if (!(o instanceof String s)) {
            switch (o.hashCode()) {
                default:
                    return 0;
            }
        }
        return s.length();
    }

    int switchRules(Object o) {
        if (!(o instanceof String s)) {
            switch (o.hashCode()) {
                case 1 -> {
                    return 0;
                }
                default -> throw new RuntimeException();
            }
        }
        return s.length();
    }

    int infiniteLoop(Object o) {
        if (!(o instanceof String s)) {
            while (T) {
            }
        }
        return s.length();
    }
}
