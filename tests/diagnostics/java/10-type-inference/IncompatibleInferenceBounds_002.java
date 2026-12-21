//! verdict: javac 25.0.5 reject h=518ee00c5602375f compiler.err.cant.apply.symbol(compiler.misc.incompatible.eq.bounds,kindname.method)@2:122
class A {} class B {} class Box<U> {} class T { <X> void g(Box<X> p, Box<X> q, Box<X> r) {} void f(Box<A> a, Box<B> b) { g(a, a, b); } }
                                                                                                                      // ^^^^^^^^^^ J10002 conflicting-equality-bounds
