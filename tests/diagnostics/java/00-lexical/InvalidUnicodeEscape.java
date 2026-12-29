//! verdict: javac 27.0.1.1 reject h=09f970f49e38d6a3 compiler.err.illegal.unicode.esc@2:25
class A { String s = "\uGGGG"; }
                   //   ^ J00007 non-hex-letters-after-u
