//! tests: J24011 overridable-method-call
//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=b91e4cd307132d60 compiler.warn.possible.this.escape@9:13 compiler.warn.possible.this.escape@14:20 compiler.warn.possible.this.escape@28:17 compiler.warn.possible.this.escape@43:17
// ===== file: p/Widget.java =====
package p;

public class Widget {
    public Widget() {
        init();
        //~^ J24011 overridable-method-call
    }

    protected Widget(String name) {
        this.render();
        //~^ J24011 overridable-method-call
    }

    Widget(int size) {
        init();
    }

    public void init() {}

    protected void render() {}

    public abstract static class Shape {
        public Shape() {
            area();
            //~^ J24011 overridable-method-call
        }

        abstract double area();
    }

    public interface Named {
        default String name() {
            return "";
        }
    }

    public static class Label implements Named {
        public Label() {
            name();
            //~^ J24011 overridable-method-call
        }
    }
}
