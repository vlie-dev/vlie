//! tests: J00018 opener-then-eof
//! at: J00018@5:16 J01053@6:1
//! verdict: javac 27.0.1.1 reject h=c88eb58a02ce52dd compiler.err.unclosed.text.block@5:16 compiler.err.premature.eof@6:1
class A {
    String s = """
