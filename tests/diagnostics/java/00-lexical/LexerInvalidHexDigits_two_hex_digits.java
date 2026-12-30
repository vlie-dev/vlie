//! verdict: javac 27.0.1.1 reject h=6ce6c504a70a0b55 compiler.err.empty.char.lit@2:20 compiler.err.illegal.unicode.esc@2:25
class A { char c = '\u12'; }
                 //     ^ J00027 two-hex-digits
