//! verdict: javac 25.0.5 reject h=e826d0e15db2799d compiler.err.cant.apply.symbol(compiler.misc.incompatible.bounds,kindname.method)@2:112
class Base {} class Other {} class T { <U extends Base> U make(U u) { return u; } void f(Other o) { Object x = make(o); } }
                                                                                                            // ^^^^^^^ J10003 class-bound
