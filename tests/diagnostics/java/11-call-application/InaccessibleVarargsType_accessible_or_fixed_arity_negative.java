//! tests: J11014 accessible-or-fixed-arity
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4670d7eac0614264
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

    public void bar(B... args) {}

    void local() {
        foo(new B(), new B());
    }
}
// ===== file: app/Use.java =====
package app;

import p1.B;

class Use {
    void run() {
        new B().bar(new B(), new B());
    }
}
