//! tests: J00018 content-then-eof
//! at: J00018@5:16 J01053@7:1
//! verdict: javac 27.0.1.1 reject h=e731425757080779 compiler.err.unclosed.text.block@5:16 compiler.err.premature.eof@7:1
class A {
    String s = """
    not closed
