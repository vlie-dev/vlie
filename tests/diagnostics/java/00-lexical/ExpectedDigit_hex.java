//! verdict: javac 27.0.1.1 reject h=b16b5a3986a5ebdb compiler.err.malformed.fp.lit@2:22
class A { double d = 0x1p; }
//                   ^^^^ J00013 hex-exponent-without-digit
