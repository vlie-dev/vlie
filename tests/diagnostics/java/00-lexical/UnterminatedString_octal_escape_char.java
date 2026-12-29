//! verdict: javac 27.0.1.1 reject h=7043ac31d1174a71 compiler.err.unclosed.char.lit@2:20 compiler.err.unclosed.char.lit@2:24
class A { char c = '\79'; }
//                 ^^^^^ J00004 octal-escape-then-second-character
