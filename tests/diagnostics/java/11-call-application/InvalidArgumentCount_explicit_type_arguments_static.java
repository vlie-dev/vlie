//! tests: J11001 explicit-type-arguments-static-method
//! verdict: javac 27.0.1.1 reject h=90ee6db69f452b74 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.method)@3:49
class A { static <T> void g(T x) {} void f() { A.<String>g(1, 2); } }
                                            // ^^^^^^^^^^^^^^^^^ J11001 explicit-type-arguments-static-method
