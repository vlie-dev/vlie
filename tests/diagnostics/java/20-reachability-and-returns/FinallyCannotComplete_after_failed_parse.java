//! tests: J20008 after-failed-parse
//! xlint: finally
//! verdict: javac 27.0.1.1 reject h=ddcb64cac81c5840 compiler.warn.finally.cannot.complete@12:9 compiler.err.illegal.start.of.expr@15:17
// javac checks how a `finally` completes while it analyzes flow, which it
// never does once the parse failed.
class Cleanup {
    int value() {
        try {
            return 1;
        } finally {
            throw new IllegalStateException();
        }
//~^ J20008
    }
    int x = 1 + ;
//~^ J01008
}
