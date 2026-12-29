//! verdict: javac 27.0.1.1 reject h=5bb71fdd7e688629 compiler.err.illegal.underscore@2:22
class A { int x = 0x1_; }
               // ^^^^ J00014 trailing-underscore-in-hex
