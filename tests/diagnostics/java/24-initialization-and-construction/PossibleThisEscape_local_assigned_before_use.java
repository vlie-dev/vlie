//! tests: J24011 local-assigned-before-use
//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=03abea49e6b11a55 compiler.warn.possible.this.escape@19:22 compiler.warn.possible.this.escape@28:26 compiler.warn.possible.this.escape@36:26 compiler.warn.possible.this.escape@46:26 compiler.warn.possible.this.escape@60:26 compiler.warn.possible.this.escape@69:22
// ===== file: p/Registry.java =====
package p;

public class Registry {
    public static void add(Object o) {}
}
// ===== file: p/Flow.java =====
package p;

public class Flow {
    public Flow(Object other, boolean c) {
        Object o = other;
        if (c) {
            o = this;
        }
        Registry.add(o);
        //~^ J24011 local-assigned-before-use
    }

    public Flow(Object other, int n) {
        Object o = other;
        if (n == 1) {
            o = this;
        } else if (n == 2) {
            Registry.add(o);
            //~^ J24011 local-assigned-before-use
        }
    }

    public Flow(Object other, long n) {
        Object o = other;
        for (int i = 0; i < n; i++) {
            Registry.add(o);
            //~^ J24011 local-assigned-before-use
            o = this;
        }
    }

    public Flow(Object other, short n) {
        Object o = other;
        Object q = o;
        while (n > 0) {
            Registry.add(q);
            //~^ J24011 local-assigned-before-use
            q = o;
            o = this;
        }
    }

    public Flow(Object other, byte n) {
        Object o = other;
        try {
            n++;
        } catch (IllegalStateException e) {
            o = this;
        } catch (RuntimeException e) {
            Registry.add(o);
            //~^ J24011 local-assigned-before-use
        }
    }

    public Flow(Object other, char n) {
        Object o = other;
        o = this;
        o = other;
        Registry.add(o);
        //~^ J24011 local-assigned-before-use
    }
}
