//! verdict: javac 27.0.1.1 reject h=c8c3d4b4ea4e4021 compiler.err.illegal.forward.ref@2:19
class A { int x = y; int y = 1; }
               // ^ J24001 forward-reference
