//! verdict: javac 27.0.1.1 reject h=f730c912589a5298 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@9:16
// ===== file: A.java =====
class A {
    void n() {}
}
// ===== file: B.java =====
class B {
    void f() {
        new A().m();
//~^ J06005 method-missing-on-source-type
    }
}
// ===== after edit: A.java =====
class A {
    void n() {}
    void m() {}
}
