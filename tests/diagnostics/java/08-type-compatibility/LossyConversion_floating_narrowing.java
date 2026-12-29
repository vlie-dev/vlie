//! verdict: javac 25.0.5 reject h=8b48c235fa18ecde compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@2:48
class T { void f() { double d = 1.5; float g = d; } }
                                            // ^ J08002 floating-narrowing
