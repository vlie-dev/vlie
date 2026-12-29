//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=9510f8ed6f317f24 compiler.warn.possible.this.escape.location@21:26 compiler.warn.possible.this.escape@37:32 compiler.warn.possible.this.escape@42:37 compiler.warn.possible.this.escape@47:26 compiler.warn.possible.this.escape@53:18 compiler.warn.possible.this.escape.location@68:26 compiler.warn.possible.this.escape@74:24
// ===== file: p/Registry.java =====
package p;

public class Registry {
    public static void add(Object o) {}
}
// ===== file: p/SuperCalls.java =====
package p;

public class SuperCalls {
    public interface OpenIface {
        default void def() {}
    }

    private interface PrivateIface {
        default void ok() {}

        default void leaks() {
            Registry.add(this);
        }
    }

    public static class PublicBase {
        public void pub() {}

        public final void fin() {}

        public final void finLeaks() {
            pub();
        }
    }

    public static class SubPublic extends PublicBase implements OpenIface, PrivateIface {
        public SubPublic() {
            OpenIface.super.def();
            //~^ J24011 super-call
        }

        public SubPublic(int n) {
            PrivateIface.super.leaks();
            //~^ J24011 super-call
        }

        public SubPublic(long n) {
            Registry.add((Runnable) super::toString);
            //~^ J24011 super-call
        }

        public SubPublic(short n) {
            Runnable r = super::toString;
            r.run();
            //~^ J24011 super-call
        }

        public SubPublic(boolean b) {
            super.getClass();
            super.fin();
            PrivateIface.super.ok();
        }
    }

    private static class PrivateBase {
        public void ok() {}

        public void leaks() {
            Registry.add(this);
        }
    }

    public static class SubPrivate extends PrivateBase {
        public SubPrivate() {
            super.leaks();
            //~^ J24011 super-call
        }

        public SubPrivate(int n) {
            super.ok();
        }
    }
}
