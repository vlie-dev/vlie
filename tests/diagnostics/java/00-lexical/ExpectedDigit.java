//! verdict: javac 25.0.5 reject h=b48359dd8a05f56e compiler.err.malformed.fp.lit@2:22
class A { double d = 1e; }
                  // ^^ J00013 exponent-marker-without-digit
