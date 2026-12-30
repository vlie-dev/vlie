//! verdict: javac 27.0.1.1 reject h=c664e9f555f11331 compiler.err.cant.apply.symbol(compiler.misc.incompatible.eq.bounds,kindname.method)@2:112
class A {} class B {} class Box<U> {} class T { <X> void g(Box<X> p, Box<X> q) {} void f(Box<A> a, Box<B> b) { g(a, b); } }
                                                                                                            // ^^^^^^^ J10002 conflicting-equality-bounds
