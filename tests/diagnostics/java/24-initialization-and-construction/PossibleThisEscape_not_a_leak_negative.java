//! tests: J24011 use-that-cannot-reach-a-subclass
//! expect: none
//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=173fc59cc6b7550b
// ===== file: p/Registry.java =====
package p;

public class Registry {
    public static void add(Object o) {}
}
// ===== file: p/Base.java =====
package p;

public class Base {
    @SuppressWarnings("this-escape")
    public Base() {
        Registry.add(this);
    }
}
// ===== file: p/Quiet.java =====
package p;

public class Quiet extends Base {
    static Quiet last;
    Quiet self;
    String text;

    public Quiet() {
        super();
        helper();
        fixed();
        util(this);
        last = this;
        self = this;
        text = "x" + this;
        getClass();
        Runnable r = () -> init();
        Object o = new Object() {
            @Override
            public String toString() {
                init();
                return "";
            }
        };
        Registry.add(o);
        Registry.add((Runnable) this::fixed);
        Registry.add((Runnable) () -> System.gc());
    }

    public Quiet(Quiet other) {
        other.init();
        this.fixed();
    }

    public Quiet(int n) {
        this();
    }

    private void helper() {
        fixed();
    }

    public final void fixed() {}

    private static void util(Quiet q) {}

    public void init() {}

    public class Inner {
        public Inner() {
            Quiet.this.fixed();
            Registry.add(Quiet.this);
        }
    }

    private static class PrivateBase {
        public void open() {}
    }

    public static class Sub extends PrivateBase {
        public Sub() {
            open();
        }
    }
}
