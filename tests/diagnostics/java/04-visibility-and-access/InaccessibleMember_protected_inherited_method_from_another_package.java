//! verdict: javac 27.0.1.1 reject h=cc697a9aa59705f6 compiler.err.report.access@18:18
// `B` inherits the protected `n()` from `A` in their package `p`, and a
// call from `q` through no subclass can't access it, yet it is the call's
// one candidate (javac's `Resolve.findMethod`), so the call is reported for
// its access.
// ===== file: p/A.java =====
package p;
public class A {
    protected void n() {}
}
// ===== file: p/B.java =====
package p;
public class B extends A {}
// ===== file: q/C.java =====
package q;
class C {
    void t() {
        new p.B().n();
        //~^ J04001 protected-inherited-method-from-another-package
    }
}
