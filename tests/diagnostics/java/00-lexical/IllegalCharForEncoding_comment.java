//! verdict: javac 27.0.1.1 reject h=59aa812d3a701e9c compiler.err.illegal.char.for.encoding@3:11
class IllegalCharForEncodingComment {
    // café
//        ^ J00033 invalid-byte-in-comment
}
