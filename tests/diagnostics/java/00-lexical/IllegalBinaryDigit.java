//! verdict: javac 27.0.1.1 reject h=540f5ea5c5dd01ce compiler.err.illegal.digit.in.binary.literal@2:19
class A { int x = 0b2; }
               // ^^^ J00015 digit-above-one-after-prefix
