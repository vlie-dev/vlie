//! verdict: javac 25.0.5 reject h=ff1bf51c8cd6c6f7 compiler.err.empty.char.lit@2:34
class A { char c; void m() { c = ''; } }
                              // ^^ J00008 adjacent-quotes
