//! verdict: javac 25.0.5 reject h=5ff3671db76d615b compiler.err.invalid.hex.number@2:19 compiler.err.expected@2:21 compiler.err.expected@2:22
class A { int x = 0xQ; }
               // ^^ J00012 letter-after-hex-prefix
                 // ^ J01001
                  // ^ J01019
