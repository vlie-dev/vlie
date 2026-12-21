//! verdict: javac 25.0.5 reject h=d89c7767e5d1ceae compiler.err.prob.found.req(compiler.misc.missing.ret.val,-)@2:40
class T { String g(boolean b) { if (b) return; return "x"; } }
                                    // ^^^^^^^ J20004 bare-return-in-non-void-method
