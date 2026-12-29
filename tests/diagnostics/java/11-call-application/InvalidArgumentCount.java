//! verdict: javac 27.0.1.1 reject h=34b1f3674e5f3b5b compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.method)@2:77
class T { static int max(int a, int b) { return a > b ? a : b; } void f() { max(1); } }
                                                                         // ^^^^^^ J11001 too-few-arguments
