//! tests: J11001 explicit-type-arguments-too-many-arguments
//! verdict: javac 27.0.1.1 reject h=b405b47abe2ee1dd compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.method)@3:45
class A { <T> void m(T x) {} void f() { this.<String>m(1, 2); } }
                                     // ^^^^^^^^^^^^^^^^^^^^ J11001 explicit-type-arguments-too-many-arguments
