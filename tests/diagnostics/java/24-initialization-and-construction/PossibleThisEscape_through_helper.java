//! tests: J24011 leak-through-followed-call
//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=e1113dbbd0c61cf8 compiler.warn.possible.this.escape@15:14 compiler.warn.possible.this.escape@20:13 compiler.warn.possible.this.escape@25:17 compiler.warn.possible.this.escape.location@30:13 compiler.warn.possible.this.escape.location@34:13 compiler.warn.possible.this.escape.location@38:13 compiler.warn.possible.this.escape.location@38:13 compiler.warn.possible.this.escape.location@44:22
// ===== file: p/Registry.java =====
package p;

public class Registry {
    public static void add(Object o) {}
}
// ===== file: p/Engine.java =====
package p;

public class Engine {
    public Engine() {
        start();
        //~^ J24011 leak-through-followed-call
    }

    public Engine(int n) {
        this(n, true);
        //~^ J24011 leak-through-followed-call
    }

    public Engine(String name) {
        register(this);
        //~^ J24011 leak-through-followed-call
    }

    private Engine(int n, boolean b) {
        warm();
    }

    private void start() {
        warm();
    }

    final void warm() {
        tick();
    }

    public void tick() {}

    private static void register(Engine e) {
        Registry.add(e);
    }
}
