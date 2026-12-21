//! verdict: javac 25.0.5 reject h=4b2e4efa6b3d7c69 compiler.err.unclosed.str.lit@2:22
class A { String s = "hello
                  // ^^^^^^ J00004 string-ended-by-line-break
}
