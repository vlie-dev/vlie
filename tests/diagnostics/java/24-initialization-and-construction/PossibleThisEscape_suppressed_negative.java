//! tests: J24011 suppressed
//! expect: none
//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=9600060d4c3f9815
// ===== file: p/Muted.java =====
package p;

public class Muted {
    int size = size();

    @SuppressWarnings("this-escape")
    public Muted() {
        init();
    }

    public Muted(int n) {
        this();
    }

    public void init() {}

    public int size() {
        return 0;
    }

    public static class Field {
        @SuppressWarnings("this-escape")
        int size = size();

        public int size() {
            return 0;
        }
    }

    @SuppressWarnings("this-escape")
    public static class Whole {
        public Whole() {
            init();
        }

        public void init() {}
    }
}
