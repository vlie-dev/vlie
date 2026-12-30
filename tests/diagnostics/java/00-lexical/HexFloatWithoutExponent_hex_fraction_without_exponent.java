//! verdict: javac 27.0.1.1 reject h=328a9c670c54aa95 compiler.err.malformed.fp.lit@2:22
class A { double d = 0x1.5; }
                  // ^^^^^ J00021 hex-fraction-without-exponent
