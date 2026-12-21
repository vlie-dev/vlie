//! verdict: javac 25.0.5 reject h=644b560b8bb5a106 compiler.err.var.might.be.assigned.in.loop@2:49
class T { void h(boolean c) { final int s; do { s = 1; } while (c); } }
                                             // ^^^^^ J21003 assigned-in-do-loop
