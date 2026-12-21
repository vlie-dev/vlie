//! verdict: javac 25.0.5 reject h=3f62d24937d7f632 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@2:34
class T { void f() { boolean b = "hello"; } }
                              // ^^^^^^^ J08001 local-initializer
