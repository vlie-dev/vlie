//! tests: J11001 every-invocation-form-applicable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=530a01d9245a01bd
class B { void g(int x) {} }
class C2 { C2(int a) {} }
class Box {}
class D extends C2 { D() { super(1); } }
class U {
    U(int a) {}
    U() { this(1); }
    void f(B b) {
        b.g(1);
        new C2(1);
        new Box();
        Math.max(1, 2);
        Integer.parseInt("1");
        new StringBuilder().append("x");
    }
}
