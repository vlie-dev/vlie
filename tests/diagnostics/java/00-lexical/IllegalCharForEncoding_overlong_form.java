//! verdict: javac 25.0.5 reject h=5d53682356c0a4d9 compiler.err.illegal.char.for.encoding@3:17 compiler.err.illegal.char.for.encoding@3:18
class IllegalCharForEncodingOverlong {
    String s = "À¯";
//              ^ J00033 overlong-form
//               ^ J00033 overlong-form
}
