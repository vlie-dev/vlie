//! verdict: javac 27.0.1.1 reject h=5062a2339a4a9579 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@2:55
class A {} class B {} class T { B f(A a) { return (B) a; } }
                                               // ^^^^^ J08007 unrelated-classes
