//! verdict: javac 25.0.5 reject h=a8ce00494d69e2f8 compiler.err.array.req.but.found@2:42
class T { void f() { int n = 3; int m = n[1]; } }
                                     // ^^^^ J08004 primitive-indexed
