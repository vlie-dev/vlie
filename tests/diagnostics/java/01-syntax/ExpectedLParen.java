//! verdict: javac 27.0.1.1 reject h=7821b8fba9d78a5c compiler.err.expected@2:28 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:29 compiler.err.expected@2:34
class Foo { void bar() { if x > 0 {} } }
                        // ^ J01022 if-without-parenthesis
                              // ^ J01002
//~^^^ J06004
