//! tests: J00011 letter-o-is-not-a-base-prefix
//! verdict: javac 25.0.5 reject h=b1b25f969296507d compiler.err.expected@3:20 compiler.err.expected@3:21
class A { int x = 0o; }
                // ^ J01001
                 // ^ J01019
