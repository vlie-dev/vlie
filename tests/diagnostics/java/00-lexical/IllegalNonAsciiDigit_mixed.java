//! verdict: javac 27.0.1.1 reject h=192c9cef416313ae compiler.err.illegal.nonascii.digit@2:20
class A { int n = 1٣; }
               // ^^ J00003 non-ascii-digit-after-ascii-digit
