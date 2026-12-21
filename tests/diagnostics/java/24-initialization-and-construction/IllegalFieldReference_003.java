//! verdict: javac 25.0.5 reject h=f24f075c7d49db53 compiler.err.illegal.forward.ref@2:30
class C { int p = 1; int q = r; int r = 3; }
                          // ^ J24001 forward-reference
