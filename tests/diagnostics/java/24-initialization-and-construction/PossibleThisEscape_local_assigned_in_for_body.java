//! tests: J24011 local-assigned-before-use
//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=7d34dfad7d96f754 compiler.warn.possible.this.escape@18:24 compiler.warn.possible.this.escape@28:23
// ===== file: p/Sink.java =====
package p;

public class Sink {
    public static void take(Object o) {}
}
// ===== file: p/Loops.java =====
package p;

public class Loops {
    // A later pass of the `for` statement runs its init again after the body
    // assigned the local.
    public Loops(int n) {
        Object o = null;
        for (Sink.take(o); n > 0; n--) {
            //~^ J24011 local-assigned-before-use
            o = this;
        }
    }

    public Loops(boolean c) {
        Object o = null;
        for (Object i = o; c; c = false) {
            o = this;
            Sink.take(i);
            //~^ J24011 local-assigned-before-use
        }
    }
}
