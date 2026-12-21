//! verdict: javac 25.0.5 reject h=c5af9bbbcf6debb8 compiler.err.malformed.fp.lit@2:22
class A { double d = 0x0.1; }
                  // ^^^^^ J00021 hex-fraction-without-exponent
