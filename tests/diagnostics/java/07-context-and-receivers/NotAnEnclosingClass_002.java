//! verdict: javac 27.0.1.1 reject h=5376bb9316f07083 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:49
class Outer { class Inner { Object g() { return Stranger.this; } } }
                                             // ^^^^^^^^ J07003
