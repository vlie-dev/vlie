//! verdict: javac 27.0.1.1 reject h=e41ba6f7e9f7eb15 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.method)@2:56
class T { static void greet(String name) {} void f() { greet("a", "b"); } }
                                                    // ^^^^^^^^^^^^^^^ J11001 too-many-arguments
