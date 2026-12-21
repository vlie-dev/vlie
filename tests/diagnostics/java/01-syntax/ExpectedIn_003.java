//! verdict: javac 25.0.5 reject h=403fd744c17a8fe3 compiler.err.cant.infer.local.var.type(compiler.misc.local.missing.init,-)@2:35 compiler.err.expected@2:39 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:40 compiler.err.expected@2:45
class Foo { void bar() { for (var item items) {} } }
                                   // ^ J01012 missing-for-each-colon
