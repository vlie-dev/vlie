//! verdict: javac 27.0.1.1 reject h=faaf5e6b4e2b0b8c compiler.err.illegal.char.for.encoding@3:18
class IllegalCharForEncodingTruncated {
    String s = "aâ‚b";
//               ^ J00033 truncated-sequence
}
