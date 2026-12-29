//! options: -encoding US-ASCII
//! verdict: javac 27.0.1.1 reject h=919ad1fcedb85fa0 compiler.err.illegal.char.for.encoding@4:20 compiler.err.illegal.char.for.encoding@4:21
class IllegalCharForEncodingAscii {
    String s = "café";
//                 ^ J00033 us-ascii-byte-above-7f
//                  ^ J00033 us-ascii-byte-above-7f
}
