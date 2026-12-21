//! verdict: javac 25.0.5 reject h=fd5521c3406d44ad compiler.err.expected@2:39 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:40 compiler.err.expected@2:44
class Foo { void bar() { for (String s list) {} } }
                                   // ^ J01012 missing-for-each-colon
