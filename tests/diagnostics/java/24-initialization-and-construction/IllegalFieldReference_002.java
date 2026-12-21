//! verdict: javac 25.0.5 reject h=9c17d57f4e386846 compiler.err.illegal.self.ref@2:19
class B { int a = a; int b = 2; }
               // ^ J24001 self-reference
