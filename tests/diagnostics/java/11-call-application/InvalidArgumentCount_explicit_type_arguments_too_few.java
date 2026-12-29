//! tests: J11001 explicit-type-arguments-too-few-arguments
//! verdict: javac 27.0.1.1 reject h=5b161def65b1f93a compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.method)@3:45
class A { <T> void m(T x) {} void f() { this.<String>m(); } }
                                     // ^^^^^^^^^^^^^^^^ J11001 explicit-type-arguments-too-few-arguments
