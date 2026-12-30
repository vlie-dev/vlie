//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=dfe13fdde6e18f62 compiler.warn.possible.this.escape@14:13 compiler.warn.possible.this.escape@19:17 compiler.warn.possible.this.escape.location@34:22 compiler.warn.possible.this.escape@41:17 compiler.warn.possible.this.escape@50:17
// ===== file: p/Registry.java =====
package p;

public class Registry {
    public static void add(Object o) {}
}
// ===== file: p/InitBlock.java =====
package p;

public class InitBlock {
    {
        init();
        //~^ J24011 initializer-block
    }

    {
        register(this);
        //~^ J24011 initializer-block
    }

    static {
        staticHelper();
    }

    public InitBlock() {}

    public InitBlock(int start) {}

    public void init() {}

    private static void register(InitBlock b) {
        Registry.add(b);
    }

    private static void staticHelper() {}

    public static class Defaulted {
        {
            init();
            //~^ J24011 initializer-block
        }

        public void init() {}
    }

    public static class Delegating {
        {
            init();
            //~^ J24011 initializer-block
        }

        public Delegating() {
            this(1);
        }

        private Delegating(int n) {}

        public void init() {}
    }

    public static class Safe {
        {
            fixed();
        }

        public Safe() {}

        private void fixed() {}
    }

    public static class Suppressed {
        {
            init();
        }

        @SuppressWarnings("this-escape")
        public Suppressed() {}

        public void init() {}
    }

    public static final class Closed {
        {
            Registry.add(this);
        }

        public Closed() {}
    }
}
