//! options: -encoding Cp1252
//! verdict: javac 27.0.1.1 reject h=3d6086d8ed0cb321 compiler.err.illegal.char.for.encoding@4:17
class IllegalCharForEncodingWindows1252 {
    String s = "ÅÄ";
//              ^ J00033 windows-1252-undefined-byte
}
