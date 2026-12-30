//! verdict: javac 27.0.1.1 reject h=01e7cbbd1836ecd2 compiler.err.prob.found.req(compiler.misc.unexpected.ret.val,-)@2:29
class T { void f() { return 1; } }
                  // ^^^^^^^^^ J20005 value-return-in-void-method
