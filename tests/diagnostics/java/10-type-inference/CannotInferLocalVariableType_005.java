//! verdict: javac 27.0.1.1 reject h=e4ae1a9b1cbac22f compiler.err.cant.infer.local.var.type(compiler.misc.local.cant.infer.void,-)@2:38
class T { void v() {} void f() { var c = v(); } }
                              // ^^^^^ J10004 void-call-initializer
