//! verdict: javac 27.0.1.1 reject h=a1619a8425fc96a4 compiler.err.illegal.unicode.esc@2:26
class A { String s = "\u1"; }
                   //    ^ J00027 one-hex-digit
