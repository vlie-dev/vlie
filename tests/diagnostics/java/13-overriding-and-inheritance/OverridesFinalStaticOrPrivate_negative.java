//! tests: J13007 private-final-method-not-inherited
//! tests: J13013 static-hides-static
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c7b909ac1b80a503
class A {
    private final void f() {}
    static void s() {}
}
class B extends A {
    final void f() {}
    static void s() {}
}
