//! verdict: javac 25.0.5 reject h=1df41ad9eaa44a31 compiler.err.illegal.digit.in.binary.literal@2:19
class A { int x = 0b3; }
               // ^^^ J00015 digit-above-one-after-prefix
