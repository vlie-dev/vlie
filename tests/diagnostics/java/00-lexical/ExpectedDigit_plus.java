//! verdict: javac 27.0.1.1 reject h=db96d4531b5926b8 compiler.err.malformed.fp.lit@2:22
class A { double d = 1e+; }
                  // ^^^ J00013 signed-exponent-without-digit
