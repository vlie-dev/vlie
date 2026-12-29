//! tests: J00011 binary-prefix-without-digits
//! verdict: javac 27.0.1.1 reject h=b1b25f969296507d compiler.err.expected@3:20 compiler.err.expected@3:21
class A { int x = 0o; }
                // ^ J01001
                 // ^ J01019
