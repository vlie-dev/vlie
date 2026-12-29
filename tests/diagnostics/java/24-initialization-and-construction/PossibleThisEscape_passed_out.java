//! tests: J24011 this-passed-out
//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=13fd16592219d636 compiler.warn.possible.this.escape@17:22 compiler.warn.possible.this.escape@23:22 compiler.warn.possible.this.escape@28:22 compiler.warn.possible.this.escape@33:24 compiler.warn.possible.this.escape@38:22 compiler.warn.possible.this.escape@43:22 compiler.warn.possible.this.escape@48:22 compiler.warn.possible.this.escape@53:22
// ===== file: p/Registry.java =====
package p;

public class Registry {
    public static void add(Object o) {}

    public Registry(Object o) {}
}
// ===== file: p/Service.java =====
package p;

public class Service {
    public Service() {
        Registry.add(this);
        //~^ J24011 this-passed-out
    }

    public Service(int n) {
        Object self = this;
        Registry.add(self);
        //~^ J24011 this-passed-out
    }

    public Service(long n) {
        Registry.add((Object) this);
        //~^ J24011 this-passed-out
    }

    public Service(boolean b) {
        Registry.add(b ? this : null);
        //~^ J24011 this-passed-out
    }

    public Service(String s) {
        new Registry(this);
        //~^ J24011 this-passed-out
    }

    public Service(char c) {
        Sibling.take(this);
        //~^ J24011 this-passed-out
    }

    public Service(short s) {
        Registry.add((Runnable) this::run);
        //~^ J24011 this-passed-out
    }

    public Service(byte b) {
        Registry.add((Runnable) () -> run());
        //~^ J24011 this-passed-out
    }

    public void run() {}
}

class Sibling {
    static void take(Object o) {}
}
