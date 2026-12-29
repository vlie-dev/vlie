//! verdict: javac 27.0.1.1 reject h=24b4a8f18d905ef4 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@2:30
class T { void f() { int x = "hello"; } }
                          // ^^^^^^^ J08001 local-initializer
