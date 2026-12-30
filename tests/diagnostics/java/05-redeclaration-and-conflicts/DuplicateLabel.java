//! verdict: javac 27.0.1.1 reject h=bf647bb2ebadcd62 compiler.err.label.already.in.use@2:43
class Foo { void foo() { outer: for(;;) { outer: for(;;) {} } } }
//                                        ^ J05004 nested-same-label
