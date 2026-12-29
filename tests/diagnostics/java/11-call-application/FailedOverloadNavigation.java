//! verdict: javac 27.0.1.1 reject h=041303ae35ea743b compiler.err.cant.apply.symbols(-,kindname.method)@9:9 compiler.err.ref.ambiguous@10:9
class X {}
class Y {}
class Z {}
class A {
    void f(X x) {}
    void f(Y y) {}
    void g(Z z, X x) {
        f(z); //~ J11002
        f(null); //~ J11006
        f(x);
    }
}
