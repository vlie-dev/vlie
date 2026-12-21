//! verdict: javac 25.0.5 reject h=be4ba909288790fc compiler.err.cant.inherit.from.final@2:64
final class Sealed { int x() { return 0; } } class Sub extends Sealed {}
                                                            // ^^^^^^ J13011 final-source-class
