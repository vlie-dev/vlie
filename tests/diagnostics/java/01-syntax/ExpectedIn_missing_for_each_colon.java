//! verdict: javac 27.0.1.1 reject h=e3b4b7ca64beed9a compiler.err.expected@2:36 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:37 compiler.err.expected@2:39
class Foo { void bar() { for (int x xs) {} } }
                                // ^ J01012 missing-for-each-colon
//                                  ^ J06004
//                                    ^ J01001
