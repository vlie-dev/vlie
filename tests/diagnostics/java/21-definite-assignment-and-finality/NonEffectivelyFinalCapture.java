//! verdict: javac 27.0.1.1 reject h=72c68d5df009550c compiler.err.cant.ref.non.effectively.final.var(compiler.misc.lambda,-)@2:89
interface R { void run(); } class T { void g(int x) {} R f() { int n = 0; R r = () -> g(n); n = 1; return r; } }
                                                                                     // ^ J21007 reassigned-after-capture
