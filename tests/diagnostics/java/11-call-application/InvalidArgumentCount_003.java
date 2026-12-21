//! verdict: javac 25.0.5 reject h=87d915c9ea8961c9 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.method)@2:46
class T { static void noArgs() {} void f() { noArgs(1, 2); } }
                                          // ^^^^^^^^^^^^ J11001 too-many-arguments
