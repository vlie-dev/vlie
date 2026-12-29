//! options: -encoding Shift_JIS
//! verdict: javac 25.0.5 reject h=3fa59bb0ef35b3ea compiler.err.illegal.char.for.encoding@4:18 compiler.err.illegal.char.for.encoding@6:17
class IllegalCharForEncodingShiftJis {
    String s = "Ç†Å0Ç¢";
//               ^ J00033 shift-jis-invalid-lead-trail
    String t = "ÄÅÄ";
//              ^ J00033 shift-jis-unmapped-byte
}
