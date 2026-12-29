//! verdict: javac 27.0.1.1 reject h=2a04bdaa99307c3f compiler.err.var.might.be.assigned.in.loop@2:76
class T { void f(int n) { final int x; for (int i = 0; i < n; i = i + 1) { x = i; } } }
                                                                        // ^^^^^ J21003 assigned-in-for-loop
