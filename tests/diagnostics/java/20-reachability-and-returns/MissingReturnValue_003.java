//! verdict: javac 25.0.5 reject h=826c36f5b373e148 compiler.err.prob.found.req(compiler.misc.missing.ret.val,-)@2:21
class T { int h() { return; } int k() { return 1; } }
                 // ^^^^^^^ J20004 bare-return-in-non-void-method
