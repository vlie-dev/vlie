//! verdict: javac 25.0.5 reject h=221e2eb02a276788 compiler.err.invalid.permits.clause(compiler.misc.must.not.be.same.class,-)@2:28
sealed interface S permits S {}
                        // ^ J14015 permits-itself
