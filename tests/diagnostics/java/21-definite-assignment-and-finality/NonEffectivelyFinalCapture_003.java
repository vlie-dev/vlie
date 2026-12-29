//! verdict: javac 27.0.1.1 reject h=022b92916347850b compiler.err.cant.ref.non.effectively.final.var(compiler.misc.lambda,-)@2:94
interface R { void run(); } class T { void h(int x) {} R f(int p) { p = p + 1; R r = () -> h(p); return r; } }
                                                                                          // ^ J21007 parameter-reassigned-before-capture
