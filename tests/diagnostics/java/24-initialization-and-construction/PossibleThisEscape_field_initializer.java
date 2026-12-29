//! tests: J24011 field-initializer
//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=3e7075f78fa68bab compiler.warn.possible.this.escape@8:22 compiler.warn.possible.this.escape@10:23 compiler.warn.possible.this.escape@23:24 compiler.warn.possible.this.escape@32:24
// ===== file: p/Counter.java =====
package p;

public class Counter {
    int first = count();
    //~^ J24011 field-initializer
    int second = count();
    //~^ J24011 field-initializer
    static int shared = 0;

    public Counter() {}

    public Counter(int start) {}

    public int count() {
        return 1;
    }

    public static class Defaulted {
        int size = size();
        //~^ J24011 field-initializer

        public int size() {
            return 0;
        }
    }

    public static class Delegating {
        int size = size();
        //~^ J24011 field-initializer

        public Delegating() {
            this(1);
        }

        private Delegating(int n) {}

        public int size() {
            return 0;
        }
    }
}
