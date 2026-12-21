//! verdict: javac 25.0.5 reject h=70019c52ab8c29ba compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@2:55
class C {} class D {} class T { D g(C c) { return (D) c; } }
                                               // ^^^^^ J08007 unrelated-classes
