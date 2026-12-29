//! verdict: javac 27.0.1.1 reject h=aed5d299e151583b compiler.err.illegal.digit.in.octal.literal@2:20
class A { int x = 08; }
               // ^^ J00016 eight-or-nine-after-leading-zero
