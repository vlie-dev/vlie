//! verdict: javac 25.0.5 reject h=8c7c577a362edd17 compiler.err.illegal.digit.in.octal.literal@2:20
class A { int x = 09; }
               // ^^ J00016 eight-or-nine-after-leading-zero
