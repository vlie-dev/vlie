//! verdict: javac 27.0.1.1 reject h=71cf2c609a5605cf compiler.err.fp.number.too.small@2:22
class A { double d = 4.9e-325; }
                  // ^^^^^^^^ J00030 double-rounds-to-zero
