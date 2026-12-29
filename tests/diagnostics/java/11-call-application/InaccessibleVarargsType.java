//! verdict: javac 27.0.1.1 reject h=5b5d249d2717d16e compiler.err.cant.apply.symbol(compiler.misc.inaccessible.varargs.type,kindname.method)@23:20 compiler.err.cant.apply.symbol(compiler.misc.inaccessible.varargs.type,kindname.method)@25:20
// ===== file: p1/A.java =====
package p1;

class A {
    A() {}
}
// ===== file: p1/B.java =====
package p1;

public class B extends A {
    public B() {}

    public void foo(A... args) {}
}
// ===== file: app/Use.java =====
package app;

import p1.B;

class Use {
    void run() {
        new B().foo(new B(), new B());
        //~^ J11014 inaccessible-element-class
        new B().foo();
        //~^ J11014 inaccessible-element-class
    }
}
