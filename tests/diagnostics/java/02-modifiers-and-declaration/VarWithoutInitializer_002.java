//! verdict: javac 25.0.5 reject h=9f083b5d3a461313 compiler.err.cant.infer.local.var.type(compiler.misc.local.missing.init,-)@2:30
class Foo { void bar() { var s; } }
                      // ^^^^^^ J02002 local-without-initializer
