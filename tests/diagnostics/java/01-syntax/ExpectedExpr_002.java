//! verdict: javac 25.0.5 reject h=cdde2b920b2258a1 compiler.err.prob.found.req(compiler.misc.unexpected.ret.val,-)@2:35 compiler.err.illegal.start.of.expr@2:37
class Foo { void bar() { return 1 + ; } }
                                 // ^ J01008 missing-right-operand
//~^^ J20005
