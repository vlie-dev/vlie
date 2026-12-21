//! verdict: javac 25.0.5 reject h=b4c968937b6a3bd3 compiler.err.illegal.digit.in.binary.literal@2:19
class A { int x = 0b9; }
               // ^^^ J00015 digit-above-one-after-prefix
