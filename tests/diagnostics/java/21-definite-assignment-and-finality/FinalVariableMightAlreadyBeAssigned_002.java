//! verdict: javac 25.0.5 reject h=c5ac6df452f0a4ae compiler.err.var.might.already.be.assigned@2:61
class T { int g(boolean c) { final int y; if (c) { y = 1; } y = 2; return y; } }
                                                         // ^^^^^ J21002 assigned-after-conditional-assignment
