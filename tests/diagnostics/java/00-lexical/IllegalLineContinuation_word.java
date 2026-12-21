//! tests: J00022 backslash-before-line-feed
//! at: J00022@4:22 J00004@5:6 J01004@5:10
//! verdict: javac 25.0.5 reject h=8f819a4141d46808 compiler.err.unclosed.str.lit@4:22 compiler.err.illegal.esc.char@4:29 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@5:1 compiler.err.unclosed.str.lit@5:6 compiler.err.premature.eof@5:10
class A { String s = "hello\
world"; }
//~^ J06007
