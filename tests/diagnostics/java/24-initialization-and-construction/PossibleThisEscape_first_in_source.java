//! tests: J24011 one-per-unit-first-in-source
//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=c2300fc6526e0e38 compiler.warn.possible.this.escape@15:12 compiler.warn.possible.this.escape@23:12
// ===== file: p/Registry.java =====
package p;

public class Registry {
    public static void add(Object o) {}
}
// ===== file: p/Loader.java =====
package p;

public class Loader {
    public Loader() {
        foo();
        //~^ J24011 one-per-unit-first-in-source
        bar();
        Registry.add(this);
    }

    public Loader(int n) {
        help();
        foo();
        //~^ J24011 one-per-unit-first-in-source
    }

    private void help() {
        bar();
    }

    public void foo() {}

    public void bar() {}
}
