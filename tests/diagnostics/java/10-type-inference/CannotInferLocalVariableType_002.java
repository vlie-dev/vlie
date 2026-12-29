//! verdict: javac 27.0.1.1 reject h=284124f78e41d9a2 compiler.err.cant.infer.local.var.type(compiler.misc.local.lambda.missing.target,-)@2:26
class T { void f() { var y = () -> 1; } }
                  // ^^^^^ J10004 lambda-initializer
