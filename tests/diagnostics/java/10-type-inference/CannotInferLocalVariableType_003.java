//! verdict: javac 27.0.1.1 reject h=4068c87f1fa11a03 compiler.err.cant.infer.local.var.type(compiler.misc.local.array.missing.target,-)@2:26
class T { void f() { var z = {}; } }
                  // ^^^^^ J10004 array-initializer
