//! tests: J20001 yield-outside-a-switch-expression
//! verdict: javac 27.0.1.1 reject h=07eb765deb13db39 compiler.err.no.switch.expression@7:9 compiler.err.unreachable.stmt@9:13 compiler.err.no.switch.expression@14:9 compiler.err.break.outside.switch.loop@19:9 compiler.err.unreachable.stmt@21:13 compiler.err.no.switch.expression@26:9 compiler.err.unreachable.stmt@28:13
// A `yield` in no switch expression ends its path, as a `break` outside
// every loop does, although neither leaves anything.
class Yields {
    void yields() {
        yield 1;
//      ^ J19005
        int after = 1;
//          ^ J20001
    }

    int returnsNothing() {
        yield 1;
//      ^ J19005
    }

    void breaks() {
        break;
//      ^ J19001
        int after = 1;
//          ^ J20001
    }

    Runnable lambda = () -> {
        yield 1;
//      ^ J19005
        int after = 1;
//          ^ J20001
    };

    int inASwitch(int k) {
        return switch (k) {
            default -> {
                yield 1;
            }
        };
    }
}
