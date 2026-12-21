//! verdict: javac 25.0.5 reject h=185a3ebbd5cdf44e compiler.err.invalid.hex.number@2:19 compiler.err.expected@2:21 compiler.err.expected@2:22
class A { int x = 0xZ; }
               // ^^ J00012 letter-after-hex-prefix
                 // ^ J01001
                  // ^ J01019
