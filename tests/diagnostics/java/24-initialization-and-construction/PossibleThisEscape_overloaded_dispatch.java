//! tests: J24011 overloaded-concrete-dispatch
//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=df4cd081f4035632 compiler.warn.possible.this.escape.location@32:21 compiler.warn.possible.this.escape@35:17 compiler.warn.possible.this.escape@66:19
// ===== file: p/OverloadedDispatch.java =====
package p;

import java.util.function.Consumer;

public class OverloadedDispatch {
    public OverloadedDispatch() {
        Consumer<String> c = new Consumer<String>() {
            public void accept(Integer i) {
                open();
            }

            @Override
            public void accept(String s) {
                fixed();
            }
        };
        c.accept("x");
    }

    public OverloadedDispatch(int n) {
        Consumer<String> c = new Consumer<String>() {
            public void accept(Integer i) {
                fixed();
            }

            @Override
            public void accept(String s) {
                open();
            }
        };
        c.accept("x");
        //~^ J24011 overloaded-concrete-dispatch
    }

    public OverloadedDispatch(long n) {
        Consumer<String> anon = new Consumer<String>() {
            public void accept(Integer i) {
                open();
            }

            @Override
            public void accept(String s) {
                fixed();
            }
        };
        Consumer<String> ref = anon::accept;
        ref.accept("x");
    }

    public OverloadedDispatch(short n) {
        Consumer<String> anon = new Consumer<String>() {
            public void accept(Integer i) {
                fixed();
            }

            @Override
            public void accept(String s) {
                open();
            }
        };
        Consumer<String> ref = anon::accept;
        ref.accept("x");
        //~^ J24011 overloaded-concrete-dispatch
    }

    private void fixed() {}

    public void open() {}
}
