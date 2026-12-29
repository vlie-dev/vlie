//! tests: J20006 yield-inside-try
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0c66360ef1eca6f7
// A `try` completes normally only when its block (or a catch block) does and
// its `finally`, if any, does too (JLS 14.22), so a rule block that yields
// on every path of a `try` with resources or a `finally` never falls off its
// end.
class Parser {
    enum State { FIRST, MIDDLE, LAST }

    AutoCloseable lock() {
        return () -> {};
    }

    String next(State state, boolean closed) throws Exception {
        return switch (state) {
            case FIRST -> {
                try (AutoCloseable ignored = lock()) {
                    if (closed) {
                        yield "complete";
                    } else {
                        yield null;
                    }
                }
            }
            case MIDDLE -> {
                try {
                    yield "middle";
                } finally {
                    System.out.println("released");
                }
            }
            case LAST -> {
                try (AutoCloseable ignored = lock()) {
                    yield "last";
                } catch (RuntimeException e) {
                    throw e;
                }
            }
        };
    }
}
