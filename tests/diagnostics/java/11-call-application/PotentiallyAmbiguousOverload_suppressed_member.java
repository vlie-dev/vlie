//! tests: J11009 suppressed-method-leaves-the-rest
//! xlint: overloads
//! verdict: javac 27.0.1.1 accept h=365e4bcebd73b031 compiler.warn.potentially.ambiguous.overload@12:10 compiler.warn.potentially.ambiguous.overload@22:10
interface A1 { void a(String s); }
interface B1 { void b(String s); }
interface C1 { void c(String s); }

class Middle {
    void m(A1 a) {}
    @SuppressWarnings("overloads")
    void m(B1 b) {}
    void m(C1 c) {}
    //~^ J11009 suppressed-method-leaves-the-rest
}

class Base {
    @SuppressWarnings("overloads")
    void n(A1 a) {}
}

class Inherits extends Base {
    void n(B1 b) {}
    //~^ J11009 suppressed-method-leaves-the-rest
}
