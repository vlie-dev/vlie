//! verdict: javac 27.0.1.1 reject h=de726e77075174d2 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@2:15
class Foo {} @Foo class C {}
          // ^^^^ J15005 source-class
