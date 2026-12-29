//! tests: J24011 class-or-constructor-not-reachable-from-a-subclass
//! expect: none
//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=0b95a3a96d9260e0
// ===== file: p/Registry.java =====
package p;

public class Registry {
    public static void add(Object o) {}
}
// ===== file: p/Closed.java =====
package p;

public final class Closed {
    public Closed() {
        init();
        Registry.add(this);
    }

    public void init() {}
}
// ===== file: p/Hidden.java =====
package p;

class Hidden {
    public Hidden() {
        init();
    }

    public void init() {}

    public static class Inner {
        public Inner() {
            init();
        }

        public void init() {}
    }
}
// ===== file: p/Outer.java =====
package p;

public class Outer {
    Outer(int n) {
        init();
    }

    private Outer(long n) {
        init();
    }

    private Outer() {}

    int size = size();

    public void init() {}

    public int size() {
        return 0;
    }

    protected static class Guarded {
        public Guarded() {
            init();
        }

        public void init() {}
    }

    public sealed static class Shape permits Circle {
        public Shape() {
            init();
        }

        public void init() {}
    }

    public static final class Circle extends Shape {}

    public enum Kind {
        A;

        Kind() {
            init();
        }

        public void init() {}
    }

    public record Pair(int a) {
        public Pair {
            Registry.add(this);
        }
    }
}
