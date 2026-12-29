//! release: 25
//! tests: J29004 compiler-argument
//! tests: J29005 compiler-argument
//! tests: J29006 compiler-argument
//! options: -XDfind=all,-diamond
//! verdict: javac 25.0.5 accept h=8542bfb2ddcf18f5 compiler.warn.potential.lambda.found@11:28 compiler.warn.local.redundant.type@14:16 compiler.warn.method.redundant.typeargs@16:37
class Finds<X> {
    interface Task { void run(); }
    <Z> Z same(Z z) { return z; }
    Finds<String> kept = new Finds<String>();
    Task task = new Task() { public void run() { } };
//~^ J29005 compiler-argument
    void test() {
        String name = "";
//~^ J29004 compiler-argument
        Object s = this.<String>same("");
//~^ J29006 compiler-argument
    }
}
