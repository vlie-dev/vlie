//! verdict: javac 25.0.5 reject h=2d280f6428c6ea03 compiler.err.final.parameter.may.not.be.assigned@2:50
class T { int g(final int p, int q) { q = p + 1; p = q; return q; } }
                                              // ^^^^^ J21005 assign-final-parameter
