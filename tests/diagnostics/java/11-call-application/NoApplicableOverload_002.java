//! verdict: javac 25.0.5 reject h=43b24ee333ae04af compiler.err.cant.apply.symbols(-,kindname.method)@2:102
class A {} class B {} class C {} class T { static void p(A a) {} static void p(B b) {} void g(C c) { p(c); } }
                                                                                                  // ^^^^ J11002 every-overload-rejects-argument
