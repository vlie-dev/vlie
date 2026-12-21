//! verdict: javac 25.0.5 reject h=5133a6988abf076d compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@2:30 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@2:43
class T { void f() { int x = "a"; int y = "b"; } }
                          // ^^^ J08001 local-initializer
                                       // ^^^ J08001 local-initializer
