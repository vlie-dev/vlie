//! verdict: javac 27.0.1.1 reject h=be3e3247a5ef67c1 compiler.err.cant.inherit.from.final@2:34
final class A {} class B extends A {}
                              // ^ J13011 final-source-class
