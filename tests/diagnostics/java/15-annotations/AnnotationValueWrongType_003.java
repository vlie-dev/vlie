//! verdict: javac 27.0.1.1 reject h=509c8ce4e2366cee compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@3:7
@interface Name { String value(); }
@Name(42) class C {}
   // ^^ J15004 integral-for-string-element
