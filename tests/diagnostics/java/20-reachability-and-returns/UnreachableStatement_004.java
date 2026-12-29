//! verdict: javac 27.0.1.1 reject h=e0c2f0733927a5af compiler.err.unreachable.stmt@2:38
class T { void f() { while (true) {} f(); } }
//                                   ^^^ J20001 statement-after-infinite-loop
