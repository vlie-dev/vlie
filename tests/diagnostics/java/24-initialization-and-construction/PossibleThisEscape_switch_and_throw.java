//! tests: J24011 switch-and-throw
//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=c8951b4062736204 compiler.warn.possible.this.escape@19:22 compiler.warn.possible.this.escape@30:20 compiler.warn.possible.this.escape@69:17
// ===== file: p/Registry.java =====
package p;

public class Registry {
    public static void add(Object o) {}
}
// ===== file: p/SwitchAndThrow.java =====
package p;

public class SwitchAndThrow {
    public SwitchAndThrow(int n) {
        Object x = switch (n) {
            case 1 -> this;
            default -> null;
        };
        Registry.add(x);
        //~^ J24011 switch-and-throw
    }

    public SwitchAndThrow(long n) {
        SwitchAndThrow target = switch ((int) n) {
            case 1 -> {
                yield this;
            }
            default -> null;
        };
        target.open();
        //~^ J24011 switch-and-throw
    }

    public SwitchAndThrow(boolean b) {
        Object unused = switch (b ? 1 : 0) {
            case 1 -> this;
            default -> null;
        };
        Object clean = switch (b ? 1 : 0) {
            case 1 -> null;
            default -> "";
        };
        Registry.add(clean);
        if (b) {
            throw new RuntimeException();
        }
    }

    public SwitchAndThrow(Object o) {
        switch (o) {
            case String s when openBool() -> {}
            default -> {}
        }
        int x = switch (o) {
            case String s when openBool() -> 1;
            default -> 2;
        };
    }

    public boolean openBool() {
        return true;
    }

    public void open() {}

    public static class SelfThrow extends RuntimeException {
        public SelfThrow(boolean b) {
            if (b) {
                throw this;
                //~^ J24011 switch-and-throw
            }
        }
    }
}
