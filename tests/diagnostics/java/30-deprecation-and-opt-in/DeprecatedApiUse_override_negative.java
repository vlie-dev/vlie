//! tests: J30002 override-itself-deprecated-or-suppressed
//! expect: none
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=0bdfa2d5ed6aca24
// An override that is deprecated itself, one under
// `@SuppressWarnings("deprecation")`, and one of a method its own
// outermost class declares use nothing deprecated.
// ===== file: lib/Monitor.java =====
package lib;

public abstract class Monitor {
    @Deprecated
    public String permission() {
        return "";
    }

    @Deprecated
    public void reset() { }
}
// ===== file: Uses.java =====
import lib.Monitor;

class Admin extends Monitor {
    @Deprecated
    @Override
    public String permission() {
        return "admin";
    }

    @SuppressWarnings("deprecation")
    @Override
    public void reset() { }
}

class Outer {
    static class Base {
        @Deprecated
        void run() { }
    }

    static class Derived extends Base {
        @Override
        void run() { }
    }
}
