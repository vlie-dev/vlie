//! verdict: javac 27.0.1.1 reject h=c012500d92c078d0 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@3:10
@interface Tag { int n(); }
@Tag(n = "x") class C {}
      // ^^^ J15004 string-for-integral-element
