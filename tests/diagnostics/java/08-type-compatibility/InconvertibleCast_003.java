//! verdict: javac 25.0.5 reject h=1d557f1bbc81fcde compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@2:55
class P {} class Q {} class T { Q h(P p) { return (Q) p; } }
                                               // ^^^^^ J08007 unrelated-classes
