//! verdict: javac 27.0.1.1 reject h=497e9da54f821935 compiler.err.unclosed.str.lit@3:16
class A {
    String s = "unterminated
            // ^^^^^^^^^^^^^ J00004 string-ended-by-line-break
}
