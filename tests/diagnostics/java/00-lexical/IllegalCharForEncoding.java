//! verdict: javac 27.0.1.1 reject h=71238af18b1f19cc compiler.err.illegal.char.for.encoding@3:18
class IllegalCharForEncoding {
    String s = "aÿb";
//               ^ J00033 invalid-byte-in-string
}
