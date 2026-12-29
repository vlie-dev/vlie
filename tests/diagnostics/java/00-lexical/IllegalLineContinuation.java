//! tests: J00022 backslash-before-line-feed
//! at: J00022@4:22 J00004@5:5 J01004@5:9
//! verdict: javac 27.0.1.1 reject h=bc8a43cc0f61da99 compiler.err.unclosed.str.lit@4:22 compiler.err.illegal.esc.char@4:28 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@5:1 compiler.err.unclosed.str.lit@5:5 compiler.err.premature.eof@5:9
class A { String s = "cont\
next"; }
//~^ J06007
