//! verdict: javac 27.0.1.1 reject h=329ff763b60b0246 compiler.err.orphaned@2:24
class Foo { void f() { case 1: } }
                    // ^^^^ J01076 case-in-block
