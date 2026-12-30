//! verdict: javac 27.0.1.1 reject h=cab98348be67db37 compiler.err.final.parameter.may.not.be.assigned@2:33
class T { void f(final int p) { p++; } }
//                              ^^^ J21005 increment-final-parameter
