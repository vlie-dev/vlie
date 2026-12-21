//! expect: none
//! verdict: javac 25.0.5 accept h=7bb75f2450e8f258
// ===== file: A.java =====
class A {
    void m() {}
}
// ===== file: B.java =====
class B {
    void f() {
        new A().m();
    }
}
// ===== after edit: A.java =====
class A {
    void n() {}
}
