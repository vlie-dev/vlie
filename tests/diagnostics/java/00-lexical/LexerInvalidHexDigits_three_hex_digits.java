//! verdict: javac 27.0.1.1 reject h=5ab219b57a1602b3 compiler.err.illegal.unicode.esc@2:28
class A { String s = "\u0AB"; }
                   //      ^ J00027 three-hex-digits
