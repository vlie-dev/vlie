//! verdict: javac 25.0.5 reject h=3800ad908bfc10d2 compiler.err.cant.apply.symbols(-,kindname.method)@2:91
class Box {} class T { static void m(int x) {} static void m(double d) {} void g(Box b) { m(b); } }
                                                                                       // ^^^^ J11002 every-overload-rejects-argument
