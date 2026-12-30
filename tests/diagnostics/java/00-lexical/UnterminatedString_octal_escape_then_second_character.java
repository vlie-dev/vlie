//! verdict: javac 27.0.1.1 reject h=d9ca28baa0ed736b compiler.err.unclosed.char.lit@2:20 compiler.err.unclosed.char.lit@2:24
class A { char c = '\79'; }
//                 ^^^^^ J00004 octal-escape-then-second-character
//                     ^ J00004
