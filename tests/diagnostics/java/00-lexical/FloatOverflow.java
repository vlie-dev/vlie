//! verdict: javac 25.0.5 reject h=75aeee339ee36bf3 compiler.err.fp.number.too.large@2:22
class A { double d = 1e1000; }
                  // ^^^^^^ J00029 double-above-max
