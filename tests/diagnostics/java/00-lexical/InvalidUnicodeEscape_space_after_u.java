//! verdict: javac 25.0.5 reject h=864e7158d8f7c124 compiler.err.illegal.unicode.esc@2:25
class A { String s = "\u test"; }
                   //   ^ J00007 space-after-u
