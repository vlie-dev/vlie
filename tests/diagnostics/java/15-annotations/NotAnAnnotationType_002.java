//! verdict: javac 27.0.1.1 reject h=3c746f3e4a776591 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@2:19
interface Bar {} @Bar class C {}
              // ^^^^ J15005 source-interface
