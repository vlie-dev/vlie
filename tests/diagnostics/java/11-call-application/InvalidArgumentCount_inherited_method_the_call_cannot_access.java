//! tests: J11001 inherited-method-the-call-cannot-access
//! verdict: javac 27.0.1.1 reject h=794d4a17d3e068cc compiler.err.not.def.public.cant.access@19:18 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.method)@21:18
// `B` inherits the package-private `n()` from `A` in their package `p`, and
// a call from `q` can't access it, yet it is the call's one candidate
// (javac's `Resolve.findMethod`): the call without arguments is reported for
// its access, and the call with one for its count.
// ===== file: p/A.java =====
package p;
public class A {
    void n() {}
}
// ===== file: p/B.java =====
package p;
public class B extends A {}
// ===== file: q/C.java =====
package q;
class C {
    void t() {
        new p.B().n();
        //~^ J04001 package-private-inherited-method-from-another-package
        new p.B().n(1);
        //~^ J11001 inherited-method-the-call-cannot-access
    }
}
