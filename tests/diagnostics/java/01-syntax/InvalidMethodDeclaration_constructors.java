//! tests: J01103 constructors
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3ca310f8ea0166b2
// A constructor named for its class, a nested class's included, and a
// record's compact constructor need no result type.
class Tasks {
    Tasks() {}

    static class Step {
        Step(int order) {}
    }

    record Span(int from, int to) {
        Span {
            if (from > to) {
                throw new IllegalArgumentException();
            }
        }
    }

    enum Kind {
        ONE;

        Kind() {}
    }
}
