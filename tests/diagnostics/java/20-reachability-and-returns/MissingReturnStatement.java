//! verdict: javac 27.0.1.1 reject h=c573dc514c94bc22 compiler.err.missing.ret.stmt@2:47
class T { int f(boolean b) { if (b) return 1; } }
                                           // ^ J20003 if-without-else
