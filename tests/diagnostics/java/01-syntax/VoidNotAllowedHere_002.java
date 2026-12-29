//! verdict: javac 27.0.1.1 reject h=0db653c3e31788db compiler.err.void.not.allowed.here@2:36 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@2:42
class Foo { void f() { Object o = (void) null; } }
                               // ^^^^^^^^^^^ J08001
                                // ^^^^ J01072 void-cast
