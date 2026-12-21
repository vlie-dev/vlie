//! verdict: javac 25.0.5 reject h=300a17d730b8e523 compiler.err.final.parameter.may.not.be.assigned@2:36
class T { void h(final String s) { s = "x"; } }
                                // ^^^^^^^ J21005 assign-final-parameter
