//! verdict: javac 27.0.1.1 reject h=bf4d8474b6250ddc compiler.err.illegal.char.for.encoding@3:17
class IllegalCharForEncodingSurrogate {
    String s = "í €";
//              ^ J00033 encoded-surrogate
}
