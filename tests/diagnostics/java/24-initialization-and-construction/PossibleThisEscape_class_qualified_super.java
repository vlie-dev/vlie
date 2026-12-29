//! tests: J24011 class-qualified-super
//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=a8ee42ccd9f71304 compiler.warn.possible.this.escape@16:27 compiler.warn.possible.this.escape@29:13 compiler.warn.possible.this.escape.location@41:30
// ===== file: p/ClassQualifiedSuper.java =====
package p;

public class ClassQualifiedSuper {
    public static class Base {
        public void open() {}

        public final void fixed() {}
    }

    public static class Sub extends Base {
        public Sub() {
            Sub.super.open();
            //~^ J24011 class-qualified-super
        }

        public Sub(int n) {
            Sub.super.fixed();
        }

        public Sub(long n) {
            new DeepSuper();
        }

        public Sub(short n) {
            new DeepThis();
            //~^ J24011 class-qualified-super
        }

        class DeepSuper {
            DeepSuper() {
                Sub.super.open();
            }
        }

        class DeepThis {
            DeepThis() {
                Sub.this.open();
            }
        }
    }
}
