//! verdict: javac 27.0.1.1 reject h=04177ce8b3303e4d compiler.err.cant.infer.local.var.type(compiler.misc.local.cant.infer.null,-)@2:26
class T { void f() { var x = null; } }
                  // ^^^^^ J10004 null-initializer
