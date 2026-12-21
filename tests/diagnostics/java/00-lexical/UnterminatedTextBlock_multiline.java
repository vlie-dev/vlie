//! tests: J00018 content-then-eof
//! at: J00018@4:22 J01001@6:13 J01053@8:15
//! verdict: javac 25.0.5 reject h=16699b51b0fff03e compiler.err.unclosed.text.block@4:22 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@6:5 compiler.err.expected@6:13 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@8:5 compiler.err.premature.eof@8:15
class A { String s = """
    line one
    line two
//~^ J06007
    still open
//~^ J06007