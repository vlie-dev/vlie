//! verdict: javac 27.0.1.1 reject h=8b705ef670d7dfc4 compiler.err.malformed.fp.lit@2:22
class A { double d = 1e-; }
                  // ^^^ J00013 signed-exponent-without-digit
