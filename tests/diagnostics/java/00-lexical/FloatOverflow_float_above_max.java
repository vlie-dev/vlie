//! verdict: javac 27.0.1.1 reject h=8d92ad8e7cbd4c25 compiler.err.fp.number.too.large@2:21
class A { float f = 1e100f; }
                 // ^^^^^^ J00029 float-above-max
