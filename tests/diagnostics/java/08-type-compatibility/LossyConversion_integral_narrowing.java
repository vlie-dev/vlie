//! verdict: javac 25.0.5 reject h=e6b7c54fd7bdb112 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@2:42
class T { void f() { int i = 3; byte b = i; } }
                                      // ^ J08002 integral-narrowing
