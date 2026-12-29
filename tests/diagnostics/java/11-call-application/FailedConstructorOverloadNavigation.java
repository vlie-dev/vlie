//! verdict: javac 27.0.1.1 reject h=8de7c85c2cb8712c compiler.err.ref.ambiguous@8:11 compiler.err.ref.ambiguous@11:11 compiler.err.cant.apply.symbols(-,kindname.constructor)@13:9 compiler.err.ref.ambiguous@14:9
class X {}
class Y {}
class Z {}
class B<T> {
    B(X x) {}
    B(Y y) {}
    B() { this(null); } //~ J11006
}
class A extends B<String> {
    A() { super(null); } //~ J11006
    void g(Z z) {
        new B<String>(z); //~ J11002
        new B<>(null); //~ J11006
    }
}
