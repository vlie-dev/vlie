//! verdict: javac 25.0.5 reject h=031ff5f0ba4a4c44 compiler.err.cant.infer.local.var.type(compiler.misc.local.missing.init,-)@2:30
class Foo { void baz() { var list; } }
                      // ^^^^^^^^^ J02002 local-without-initializer
