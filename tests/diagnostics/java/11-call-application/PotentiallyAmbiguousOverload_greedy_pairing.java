//! tests: J11009 greedy-pairing
//! xlint: overloads
//! verdict: javac 27.0.1.1 accept h=401100b67594093f compiler.warn.potentially.ambiguous.overload@12:10 compiler.warn.potentially.ambiguous.overload@18:10 compiler.warn.potentially.ambiguous.overload@21:10
interface A1 { void a(String s); }
interface B1 { void b(String s); }
interface C1 { void c(String s); }
interface D1 { void d(String s); }

class Three {
    void m(A1 a) {}
    void m(B1 b) {}
    void m(C1 c) {}
    //~^ J11009 greedy-pairing
}

class Four {
    void m(A1 a) {}
    void m(B1 b) {}
    //~^ J11009 greedy-pairing
    void m(C1 c) {}
    void m(D1 d) {}
    //~^ J11009 greedy-pairing
}
