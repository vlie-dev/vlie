//! verdict: javac 25.0.5 reject h=245dd84c98d13de2 compiler.err.repeated.interface@2:39
interface X {} interface Y extends X, X {}
                                   // ^ J13003 interface-extends-twice
