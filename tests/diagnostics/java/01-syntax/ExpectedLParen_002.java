//! verdict: javac 27.0.1.1 reject h=637ade5649ebc1e1 compiler.err.expected@2:31 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:32 compiler.err.expected@2:37
class Foo { void bar() { while x > 0 {} } }
                           // ^ J01022 while-without-parenthesis
                                 // ^ J01002
//~^^^ J06004
