//! tests: J20008 loop-on-constant-true-condition
//! xlint: finally
//! verdict: javac 27.0.1.1 accept h=548f674488acaaba compiler.warn.finally.cannot.complete@17:9 compiler.warn.finally.cannot.complete@30:9 compiler.warn.finally.cannot.complete@40:13
// Whether the loop ends the `finally` is flow analysis's question: a
// constant condition and a `break` that leaves only a nested loop keep it
// running for ever, and a lambda body's `finally` is judged as its own.
class Cleanup {
    static final boolean FOREVER = true;

    int constantCondition() {
        try {
            return 1;
        } finally {
            while (FOREVER) {
                System.out.println();
            }
        }
//~^ J20008
    }

    int nestedBreak() {
        try {
            return 1;
        } finally {
            while (true) {
                for (;;) {
                    break;
                }
            }
        }
//~^ J20008
    }

    Runnable task() {
        return () -> {
            try {
                System.out.println();
            } finally {
                return;
            }
//~^ J20008
        };
    }
}
