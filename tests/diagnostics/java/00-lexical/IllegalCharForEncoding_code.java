//! verdict: javac 25.0.5 reject h=1cbecb3b174a7d67 compiler.err.illegal.char@3:15 compiler.err.illegal.char.for.encoding@3:15
class IllegalCharForEncodingCode {
    int x = 1 þ+ 2;
//            ^ J00033 invalid-byte-in-code
}
