//! verdict: javac 25.0.5 reject h=a17b43e2624ebc76 compiler.err.prob.found.req(compiler.misc.unexpected.ret.val,-)@2:45
class T { void g(boolean b) { if (b) return 2; } }
                                  // ^^^^^^^^^ J20005 value-return-in-void-method
