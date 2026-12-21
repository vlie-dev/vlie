//! verdict: javac 25.0.5 reject h=d2c8fe0f679d8483 compiler.err.illegal.digit.in.octal.literal@2:21
class A { int x = 0789; }
//                ^^^^ J00016 eight-or-nine-after-octal-digits
