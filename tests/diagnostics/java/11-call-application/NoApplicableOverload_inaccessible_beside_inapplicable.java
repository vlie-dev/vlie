//! verdict: javac 27.0.1.1 reject h=c71eb273273b9ebf compiler.err.cant.apply.symbol(compiler.misc.report.access,kindname.method)@39:16 compiler.err.cant.apply.symbols(-,kindname.method)@41:16 compiler.err.cant.apply.symbols(-,kindname.method)@43:16 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@45:22
// javac folds an inaccessible applicable method into the inapplicable
// candidates it reports when another candidate is inapplicable or also
// inaccessible (JDK-8255968), and checks access only of an applicable one.
// The compact form leaves out a candidate of another arity, so `m` keeps
// its access error. An accessible method a later phase finds, a variable-
// arity `drop`, wins over an inaccessible one the first phase finds.
// ===== file: p/Owner.java =====
package p;

public class Owner {
    private static void m(String s) {}

    public static void m(Integer i, int j) {}

    public static void n(Integer i) {}

    private static void n(String s) {}

    private static void two(String s) {}

    private static void two(CharSequence s) {}

    private static void lone(String s) {}

    public static void ok(String s) {}

    private static void ok(CharSequence s) {}

    private static void drop(int i, String s) {}

    public static void drop(int i, String... s) {}
}
// ===== file: q/User.java =====
package q;

class User {
    void run() {
        p.Owner.m("x");
        //~^ J04001 inaccessible-beside-another-arity
        p.Owner.n("x");
        //~^ J11002 inaccessible-beside-inapplicable
        p.Owner.two("x");
        //~^ J11002 inaccessible-beside-inapplicable
        p.Owner.lone(1);
        //~^ J11003 inaccessible-and-inapplicable
        p.Owner.ok("x");
        p.Owner.drop(1, "x");
    }
}
