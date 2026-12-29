//! verdict: javac 27.0.1.1 reject h=ff1a8b64bb2d38e6 compiler.err.illegal.unicode.esc@3:24
class A {
    // a path like C:\users\name in a comment
//                     ^ J00007 malformed-escape-in-comment
}
