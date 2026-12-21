//! verdict: javac 25.0.5 reject h=4d55124390518f95 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@2:18
enum Kind { A } @Kind class C {}
             // ^^^^^ J15005 source-enum
