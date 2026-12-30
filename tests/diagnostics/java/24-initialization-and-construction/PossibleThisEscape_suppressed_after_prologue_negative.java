//! tests: J24011 suppressed
//! expect: none
//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=639064f9e7c4ec36
// ===== file: p/Sink.java =====
package p;

public class Sink {
    public static void take(Object o) {}
}
// ===== file: p/Checked.java =====
package p;

public class Checked {
    Object handle = leak();

    // The prologue before `this()` doesn't make this constructor run the
    // initializers: the suppressed constructor it invokes runs them.
    public Checked(int x) {
        if (x < 0) {
            throw new IllegalArgumentException();
        }
        this();
    }

    @SuppressWarnings("this-escape")
    public Checked() {}

    private Object leak() {
        Sink.take(this);
        return null;
    }

    public static class Chained {
        Object handle = leak();

        public Chained(int x) {
            int y = x + 1;
            this(y, "");
        }

        private Chained(int y, String s) {
            this();
        }

        @SuppressWarnings("this-escape")
        public Chained() {}

        private Object leak() {
            Sink.take(this);
            return null;
        }
    }
}
