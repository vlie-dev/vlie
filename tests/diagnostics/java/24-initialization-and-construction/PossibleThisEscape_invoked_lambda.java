//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=aa9dd41a5fdd2a0e compiler.warn.possible.this.escape@17:14 compiler.warn.possible.this.escape@22:38 compiler.warn.possible.this.escape@28:14 compiler.warn.possible.this.escape@34:14 compiler.warn.possible.this.escape@40:22
// ===== file: p/Registry.java =====
package p;

public class Registry {
    public static void add(Object o) {}
}
// ===== file: p/Runner.java =====
package p;

import java.util.function.Supplier;

public class Runner {
    public Runner() {
        Runnable r = () -> open();
        r.run();
        //~^ J24011 invoked-lambda
    }

    public Runner(int n) {
        ((Runnable) () -> open()).run();
        //~^ J24011 invoked-lambda
    }

    public Runner(long n) {
        Runnable r = this::open;
        r.run();
        //~^ J24011 invoked-lambda
    }

    public Runner(short n) {
        Supplier<Object> s = () -> this;
        s.get();
        //~^ J24011 invoked-lambda
    }

    public Runner(byte n) {
        Runnable r = () -> open();
        Registry.add(r);
        //~^ J24011 invoked-lambda
    }

    public Runner(boolean b) {
        Runnable unused = () -> open();
        Runnable safe = () -> fixed();
        safe.run();
        Runnable safeRef = this::fixed;
        safeRef.run();
        Supplier<Object> nothing = () -> null;
        nothing.get();
    }

    private void fixed() {}

    public void open() {}
}
