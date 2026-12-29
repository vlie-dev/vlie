//! verdict: javac 27.0.1.1 reject h=741bdab8395d4f75 compiler.err.missing.ret.stmt@2:61
class T { int f(int y) { while (true) { if (y > 0) break; } } }
//                                                          ^ J20003 loop-exited-by-break
