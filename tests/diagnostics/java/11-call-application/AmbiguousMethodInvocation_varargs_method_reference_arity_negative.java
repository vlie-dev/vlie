//! expect: none
//! verdict: javac 27.0.1.1 accept h=5b02df19bee48f4b
class A { interface I { void f(String s, Object... p); } void n(I i) {} void n(Runnable r) {} void g(String s, Object... p) {} void m() { n(this::g); } }
