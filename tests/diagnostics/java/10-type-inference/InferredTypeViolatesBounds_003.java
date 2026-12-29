//! verdict: javac 27.0.1.1 reject h=f43a4ca41d3beea3 compiler.err.cant.apply.symbol(compiler.misc.incompatible.bounds,kindname.method)@2:96
interface Named {} class Elem {} class T { <U extends Named> void reg(U u) {} void f(Elem e) { reg(e); } }
                                                                                            // ^^^^^^ J10003 interface-bound
