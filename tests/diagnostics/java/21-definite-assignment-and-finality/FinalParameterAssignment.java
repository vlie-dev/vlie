//! verdict: javac 27.0.1.1 reject h=dc66cb7b914af4b1 compiler.err.final.parameter.may.not.be.assigned@2:33
class T { void f(final int p) { p = 1; } }
                             // ^^^^^ J21005 assign-final-parameter
