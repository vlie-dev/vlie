//! tests: J24011 local-assigned-after-use
//! expect: none
//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=2caf67b32287c2e6
// ===== file: p/Registry.java =====
package p;

public class Registry {
    public static void add(Object o) {}
}
// ===== file: p/Later.java =====
package p;

public class Later {
    public Later(Object other) {
        Object o = other;
        o.hashCode();
        Registry.add(o);
        o = this;
    }

    public Later(Object other, boolean c) {
        Object o = other;
        if (c) {
            Registry.add(o);
        } else {
            o = this;
        }
    }

    public Later(Object other, int n) {
        Object o;
        o = other;
        Registry.add(o);
        o = (Object) this;
    }

    public Later(Object other, long n) {
        Object o = other;
        switch ((int) n) {
            case 1:
                Registry.add(o);
                break;
            case 2:
                o = this;
                break;
            default:
        }
    }

    public Later(Object other, short n) {
        Object o = other;
        try {
            Registry.add(o);
        } catch (RuntimeException e) {
            o = this;
        }
    }

    public Later(Object other, byte n) {
        Object o = other;
        Object q = o;
        o = this;
        Registry.add(q);
    }

    public Later(Object other, char n) {
        Object o = other;
        Object q = (o = this);
        Registry.add(q);
    }
}
