//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=2c7186b578a84460 compiler.warn.possible.this.escape@14:20 compiler.warn.possible.this.escape@20:22 compiler.warn.possible.this.escape@25:30 compiler.warn.possible.this.escape@30:26
// ===== file: p/Registry.java =====
package p;

public class Registry {
    public static void add(Object o) {}
}
// ===== file: p/Returned.java =====
package p;

public class Returned {
    public Returned() {
        self().open();
        //~^ J24011 returned-this
    }

    public Returned(int n) {
        Returned r = self();
        Registry.add(r);
        //~^ J24011 returned-this
    }

    public Returned(long n) {
        Registry.add(identity(this));
        //~^ J24011 returned-this
    }

    public Returned(short n) {
        Registry.add(wrap());
        //~^ J24011 returned-this
    }

    public Returned(boolean b) {
        self();
        self().fixed();
        Registry.add(nothing());
        Registry.add(fresh());
    }

    private Returned(byte tag) {}

    private Returned self() {
        return this;
    }

    private static Returned identity(Returned r) {
        return r;
    }

    private Object[] wrap() {
        return new Object[] { this };
    }

    private Object nothing() {
        return null;
    }

    private static Returned fresh() {
        return new Returned((byte) 0);
    }

    private void fixed() {}

    public void open() {}
}
