//! verdict: javac 27.0.1.1 reject h=d782f352f8ffc4ed compiler.err.cant.infer.local.var.type(compiler.misc.local.missing.init,-)@2:30
class Foo { void foo() { var x; } }
                          // ^ J02002 local-without-initializer
