//! verdict: javac 27.0.1.1 reject h=5d3b6838023b887f compiler.err.cant.infer.local.var.type(compiler.misc.local.mref.missing.target,-)@2:38
class T { void v() {} void f() { var m = T::v; } }
                              // ^^^^^ J10004 method-reference-initializer
