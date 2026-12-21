//! verdict: javac 25.0.5 reject h=5324c85b66f6605b compiler.err.fp.number.too.small@2:21
class A { float f = 1e-46f; }
                 // ^^^^^^ J00030 float-rounds-to-zero
