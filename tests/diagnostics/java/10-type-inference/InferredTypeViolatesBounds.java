//! verdict: javac 25.0.5 reject h=2380df9d5c6f90b6 compiler.err.cant.apply.symbol(compiler.misc.incompatible.bounds,kindname.method)@2:95
class Animal {} class Rock {} class T { <U extends Animal> void keep(U u) {} void f(Rock r) { keep(r); } }
                                                                                           // ^^^^^^^ J10003 class-bound
