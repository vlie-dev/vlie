//! verdict: javac 27.0.1.1 reject h=6714aa951e3c91f9 compiler.err.expected@2:36 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:37 compiler.err.expected@2:39
class Foo { void bar() { for (int x xs) {} } }
                                // ^ J01012 missing-for-each-colon
