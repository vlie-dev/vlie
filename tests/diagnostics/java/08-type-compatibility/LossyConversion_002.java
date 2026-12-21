//! verdict: javac 25.0.5 reject h=6e5523df261d7729 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@2:43
class T { void f() { long l = 1L; int n = l; } }
                                       // ^ J08002 integral-narrowing
