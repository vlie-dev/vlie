//! tests: J24002 enclosing-instance
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e4aa4a600b9b0d69
class Outer {
    int size;

    static class View {
        View(Object owner) {}
    }

    class KeySet extends View {
        KeySet() {
            Object owner = Outer.this;
            int known = Outer.this.size;
            super(Outer.this);
        }
    }
}
