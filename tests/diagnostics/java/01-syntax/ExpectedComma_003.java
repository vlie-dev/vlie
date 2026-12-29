//! verdict: javac 27.0.1.1 reject h=43ceff37371aa383 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@2:26 compiler.err.expected2@2:29
class Foo { void bar() { f(1 2); } }
                          // ^ J01005 call-arguments
//~^^ J06005
