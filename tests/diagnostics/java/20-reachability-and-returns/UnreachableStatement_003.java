//! verdict: javac 27.0.1.1 reject h=c741c7d4c30f5968 compiler.err.unreachable.stmt@2:62
class T { int g(boolean b) { if (b) return 1; else return 2; return 3; } }
                                                          // ^^^^^^^^^ J20001 statement-after-if-else-both-return
