//! verdict: javac 25.0.5 reject h=8771d9ab8c6fb4c1 compiler.err.illegal.esc.char@2:24
class A { String s = "\x41"; }
                  // ^^^^^^ J00024 x-with-hex-digits
