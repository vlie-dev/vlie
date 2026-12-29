//! verdict: javac 27.0.1.1 reject h=e14fdbbab0f17240 compiler.err.invalid.hex.number@2:19
class A { int x = 0x ; }
//                ^^ J00011 hex-prefix-before-whitespace
