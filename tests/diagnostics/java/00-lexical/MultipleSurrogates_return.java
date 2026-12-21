//! verdict: javac 25.0.5 reject h=7a4c685ad22f8ed0 compiler.err.illegal.char.literal.multiple.surrogates@2:29
class A { char m() { return '🫠'; } }
                         // ^^^ J00010 code-point-above-bmp
