//! verdict: javac 27.0.1.1 reject h=32d217d3a718f41d compiler.err.invalid.hex.number@2:19 compiler.err.expected@2:21 compiler.err.expected@2:22
class A { int x = 0xG; }
               // ^^ J00012 letter-after-hex-prefix
                 // ^ J01001
                  // ^ J01019
