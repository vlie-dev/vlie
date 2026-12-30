//! options: -Xdiags:verbose
//! verdict: javac 27.0.1.1 reject h=52b17fd483cc292d compiler.err.cant.apply.symbols(-,kindname.method)@19:16
// In the verbose form javac names every candidate, so an inaccessible
// applicable method beside one of another arity is `cant.apply.symbols`
// too (JDK-8255968).
// ===== file: p/Owner.java =====
package p;

public class Owner {
    private static void m(String s) {}

    public static void m(Integer i, int j) {}
}
// ===== file: q/User.java =====
package q;

class User {
    void run() {
        p.Owner.m("x");
        //~^ J11002 inaccessible-beside-inapplicable
    }
}
