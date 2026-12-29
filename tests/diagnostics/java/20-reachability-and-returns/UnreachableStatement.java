//! verdict: javac 27.0.1.1 reject h=1de9321c7393617c compiler.err.unreachable.stmt@2:35
class T { int f() { return 1; int x = 2; return x; } }
                               // ^ J20001 statement-after-return
