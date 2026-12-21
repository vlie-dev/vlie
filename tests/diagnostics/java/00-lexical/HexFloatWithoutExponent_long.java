//! verdict: javac 25.0.5 reject h=ec26bed0232dd0dc compiler.err.malformed.fp.lit@2:22
class A { double d = 0x1.ABCd; }
                  // ^^^^^^^^ J00021 hex-fraction-without-exponent
