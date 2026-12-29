//! verdict: javac 27.0.1.1 reject h=7fa73047063215d3 compiler.err.empty.char.lit@2:20
class A { char c = ''; }
                // ^^ J00008 adjacent-quotes
