//! verdict: javac 25.0.5 reject h=98d2ecb99d55f28f compiler.err.empty.char.lit@2:29
class A { char m() { return ''; } }
                         // ^^ J00008 adjacent-quotes
