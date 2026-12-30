//! verdict: javac 27.0.1.1 reject h=7120ce46f6b920f2 compiler.err.prob.found.req(compiler.misc.missing.ret.val,-)@2:21
class T { int f() { return; } }
                 // ^^^^^^^ J20004 bare-return-in-non-void-method
