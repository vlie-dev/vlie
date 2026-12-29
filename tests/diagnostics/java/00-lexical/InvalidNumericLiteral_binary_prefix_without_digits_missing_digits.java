//! verdict: javac 27.0.1.1 reject h=82da7561bc820f13 compiler.err.invalid.binary.number@2:19
class A { int x = 0B; }
               // ^^ J00011 binary-prefix-without-digits
