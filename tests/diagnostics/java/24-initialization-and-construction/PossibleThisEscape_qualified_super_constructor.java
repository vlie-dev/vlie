//! tests: J24011 qualified-super-constructor
//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=ea9b6c11d0f31be4 compiler.warn.possible.this.escape@24:17 compiler.warn.possible.this.escape@31:24
// ===== file: p/Registry.java =====
package p;

public class Registry {
    public static void add(Object value) {}
}
// ===== file: p/QualifiedSuper.java =====
package p;

public class QualifiedSuper {
    public class Base {}

    public static class Child extends QualifiedSuper.Base {
        int field = open();
        { open(); }

        public Child(QualifiedSuper outer) { outer.super(); }
        public Child(QualifiedSuper outer, int n) { this(outer); }
        public Child(QualifiedSuper outer, boolean b) {
            outer.super();
            open();
            //~^ J24011 qualified-super-constructor
        }
        public int open() { return 1; }
    }

    private static class Tracked extends QualifiedSuper.Base {
        { Registry.add(this); }
        //~^ J24011 qualified-super-constructor
        Tracked(QualifiedSuper outer) { outer.super(); }
    }

    public QualifiedSuper() { new Tracked(this); }
    public QualifiedSuper(int n) { new Tracked(null); }
}
