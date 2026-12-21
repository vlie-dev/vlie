//! verdict: javac 25.0.5 reject h=7a0cfa776bf17d4c compiler.err.var.might.already.be.assigned@2:58
class T { void h(int n) { final int z; if (n > 0) z = n; z = 5; } }
                                                      // ^^^^^ J21002 assigned-after-conditional-assignment
