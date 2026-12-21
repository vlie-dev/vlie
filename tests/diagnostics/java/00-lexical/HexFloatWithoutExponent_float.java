//! verdict: javac 25.0.5 reject h=a9ecc3af2fe0d58d compiler.err.malformed.fp.lit@2:21
class A { float f = 0x1.ABCd; }
                 // ^^^^^^^^ J00021 hex-fraction-without-exponent
