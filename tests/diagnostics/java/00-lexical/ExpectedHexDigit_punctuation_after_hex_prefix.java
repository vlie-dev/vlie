//! verdict: javac 27.0.1.1 reject h=609ededc3ac7ef2a compiler.err.invalid.hex.number@2:19
class A { int x = 0x; }
               // ^^ J00012 punctuation-after-hex-prefix
