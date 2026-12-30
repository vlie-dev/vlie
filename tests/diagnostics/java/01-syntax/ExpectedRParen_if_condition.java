//! verdict: javac 27.0.1.1 reject h=830dea1a0a03dee4 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:30 compiler.err.expected@2:31
class Foo { void bar() { if (x { } } }
                           // ^ J01002 if-condition
//~^^ J06004
