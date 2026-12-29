//! verdict: javac 27.0.1.1 reject h=710fe2042afe0d07 compiler.err.int.number.too.large@2:20
class A { long x = 0x1FFFFFFFFFFFFFFFFL; }
//~^ J00028 long-hex-literal-above-range
