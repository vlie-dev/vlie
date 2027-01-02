//! varies: long literal suffix
//! verdict: javac 27.0.1.1 reject h=34c78c1f51507d85 compiler.err.illegal.digit.in.binary.literal@3:22
class A { long x = 0b102L; }
//~^ J00015 digit-above-one-after-prefix
