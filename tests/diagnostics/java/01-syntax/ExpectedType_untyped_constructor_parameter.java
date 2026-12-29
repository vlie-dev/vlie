//! verdict: javac 27.0.1.1 reject h=3aeae203a86bacf7 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:17 compiler.err.expected@2:18
class Foo { Foo(x) {} }
              // ^ J01007 untyped-constructor-parameter
//~^^ J06007
