//! verdict: javac 25.0.5 reject h=27edfbf8af7e31db compiler.err.cant.ref.non.effectively.final.var(compiler.misc.lambda,-)@2:89
interface R { void run(); } class T { void h(int x) {} R f() { int i = 0; R r = () -> h(i); i = i + 1; return r; } }
                                                                                     // ^ J21007 reassigned-after-capture
