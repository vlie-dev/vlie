//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=3736d6fe750e9a41 compiler.warn.possible.this.escape@14:9 compiler.warn.possible.this.escape@19:29 compiler.warn.possible.this.escape.location@26:21 compiler.warn.possible.this.escape@29:9 compiler.warn.possible.this.escape@36:21 compiler.warn.possible.this.escape.location@46:21 compiler.warn.possible.this.escape@49:14 compiler.warn.possible.this.escape@54:22 compiler.warn.possible.this.escape@59:9 compiler.warn.possible.this.escape.location@77:27 compiler.warn.possible.this.escape.location@83:17 compiler.warn.possible.this.escape.location@97:19
// ===== file: p/Registry.java =====
package p;

public class Registry {
    public static void add(Object o) {}
}
// ===== file: p/Host.java =====
package p;

public class Host {
    public Host() {
        new Inner();
        //~^ J24011 class-creation
    }

    public Host(int n) {
        new Helper().trigger();
        //~^ J24011 class-creation
    }

    public Host(long n) {
        class Local {
            Local() {
                open();
            }
        }
        new Local();
        //~^ J24011 class-creation
    }

    public Host(short n) {
        new Object() {
            {
                open();
                //~^ J24011 class-creation
            }
        };
    }

    public Host(byte n) {
        Runnable r = new Runnable() {
            @Override
            public void run() {
                open();
            }
        };
        r.run();
        //~^ J24011 class-creation
    }

    public Host(boolean b) {
        Registry.add(new PublicInner());
        //~^ J24011 class-creation
    }

    public Host(float f) {
        new PrivateArg(this);
        //~^ J24011 class-creation
    }

    public Host(double d) {
        new StaticNested();
        new SafeInner();
        Registry.add(new PrivateInner());
        Object o = new Object() {
            public void later() {
                open();
            }
        };
        Registry.add(o);
    }

    class Inner {
        Inner() {
            Host.this.open();
        }
    }

    class Helper {
        void trigger() {
            open();
        }
    }

    public class PublicInner {
        public PublicInner() {}
    }

    private class PrivateInner {
        PrivateInner() {}
    }

    private static class PrivateArg {
        PrivateArg(Host h) {
            h.open();
        }
    }

    static class StaticNested {
        StaticNested() {}
    }

    class SafeInner {
        SafeInner() {
            fixed();
        }
    }

    private void fixed() {}

    public void open() {}
}
