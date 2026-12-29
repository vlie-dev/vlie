//! tests: J24011 method-declared-outside-on-this
//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=56f5479a7c36d8d9 compiler.warn.possible.this.escape@15:13 compiler.warn.possible.this.escape@20:23 compiler.warn.possible.this.escape@25:17
// ===== file: p/Base.java =====
package p;

public class Base {
    public final void seal() {}
}
// ===== file: p/Panel.java =====
package p;

public class Panel extends Base {
    public Panel() {
        seal();
        //~^ J24011 method-declared-outside-on-this
    }

    public Panel(int width) {
        super.toString();
        //~^ J24011 method-declared-outside-on-this
    }

    public Panel(String title) {
        hashCode();
        //~^ J24011 method-declared-outside-on-this
    }
}
