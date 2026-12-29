//! verdict: javac 27.0.1.1 reject h=9e6d209477776690 compiler.err.var.might.be.assigned.in.loop@2:56
class T { void g(boolean c) { final int y; while (c) { y = 1; } } }
                                                    // ^^^^^ J21003 assigned-in-while-loop
