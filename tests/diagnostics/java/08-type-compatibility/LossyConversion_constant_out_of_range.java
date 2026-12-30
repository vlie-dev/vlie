//! verdict: javac 27.0.1.1 reject h=efedb8a4f11de3d3 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@2:31
class T { void f() { byte b = 200; } }
                           // ^ J08002 constant-out-of-range
