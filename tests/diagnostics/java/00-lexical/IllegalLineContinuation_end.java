//! tests: J00022 backslash-before-line-feed
//! at: J00022@4:22 J00004@5:4 J01004@5:8
//! verdict: javac 25.0.5 reject h=7aeccc53ce794b6d compiler.err.unclosed.str.lit@4:22 compiler.err.illegal.esc.char@4:29 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@5:1 compiler.err.unclosed.str.lit@5:4 compiler.err.premature.eof@5:8
class A { String s = "start\
end"; }
//~^ J06007
