//! tests: J23001 throws-variable-defaults-to-runtime-exception
//! expect: none
//! verdict: javac 25.0.5 accept h=293698dc43be55cc
class C {
    static <E extends Exception> void fail() throws E { }
    static <E extends Throwable> E sneaky() throws E { return null; }

    void f() {
        fail();
        sneaky();
    }
}
