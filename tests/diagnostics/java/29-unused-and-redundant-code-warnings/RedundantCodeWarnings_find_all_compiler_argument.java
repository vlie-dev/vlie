//! tests: J29004 compiler-argument
//! tests: J29005 compiler-argument
//! tests: J29006 compiler-argument
//! options: -XDfind=all,-diamond
//! verdict: javac 25.0.5 accept h=06e0182fb53d7634 compiler.warn.potential.lambda.found@10:28 compiler.warn.local.redundant.type@13:16 compiler.warn.method.redundant.typeargs@15:37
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
