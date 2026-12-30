//! tests: J06005 private-method-of-a-superclass
//! verdict: javac 27.0.1.1 reject h=350dd242c7553f9a compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@19:18
// A superclass's private method is no member of its subclass (JLS 8.4.8),
// so a call through the subclass from another class finds no method of the
// name, as javac's `Symbol.isInheritedIn` decides, and is not reported for
// the private method's access.
// ===== file: p/A.java =====
package p;
public class A {
    private void m() {}
}
// ===== file: p/B.java =====
package p;
public class B extends A {}
// ===== file: q/C.java =====
package q;
class C {
    void t() {
        new p.B().m();
        //~^ J06005 private-method-of-a-superclass
    }
}
