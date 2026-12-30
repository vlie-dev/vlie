//! verdict: javac 27.0.1.1 reject h=a62a184c886dbdd2 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:49
class Outer { class Inner { Object g() { return Stranger.this; } } }
                                             // ^^^^^^^^ J06007
