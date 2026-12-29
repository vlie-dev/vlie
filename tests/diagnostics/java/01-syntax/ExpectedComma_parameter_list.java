//! verdict: javac 27.0.1.1 reject h=9f4c1bcc38c9bb30 compiler.err.missing.meth.body.or.decl.abstract@2:18 compiler.err.expected3@2:25 compiler.err.expected@2:31
class Foo { void f(int a int b) {} }
                      // ^^^ J01005 parameter-list
//               ^ J02016
//                            ^ J01049
