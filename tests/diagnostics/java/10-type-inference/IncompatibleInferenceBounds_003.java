//! verdict: javac 27.0.1.1 reject h=e1ed9975a7cd2709 compiler.err.cant.apply.symbol(compiler.misc.incompatible.eq.bounds,kindname.method)@2:146
class A {} class B {} class C {} class Pair<L, R> {} class T { <X, Y> void g(Pair<X, Y> p, Pair<X, Y> q) {} void f(Pair<A, C> a, Pair<B, C> b) { g(a, b); } }
                                                                                                                                              // ^^^^^^^ J10002 one-of-two-variables-conflicts
