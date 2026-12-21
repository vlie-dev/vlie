//! verdict: javac 25.0.5 reject h=e87c049cda986111 compiler.err.expected@2:31 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:33
class Foo { void bar() { do {} (x > 0); } }
                           // ^ J01023 parenthesis-after-do-body
//~^^ J06004
