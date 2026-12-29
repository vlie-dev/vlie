//! verdict: javac 27.0.1.1 reject h=8b35be72515a1acd compiler.err.cant.apply.symbols(-,kindname.method)@2:93
class A {} class B {} class T { static void f(int x) {} static void f(A a) {} void g(B b) { f(b); } }
                                                                                         // ^^^^ J11002 every-overload-rejects-argument
