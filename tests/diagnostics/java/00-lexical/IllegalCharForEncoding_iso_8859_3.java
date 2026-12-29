//! options: -encoding ISO-8859-3
//! verdict: javac 27.0.1.1 reject h=fd22b33618665257 compiler.err.illegal.char.for.encoding@4:18
class IllegalCharForEncodingIso88593 {
    String s = "a¥b";
//               ^ J00033 iso-8859-3-unmapped-byte
}
