//! verdict: javac 27.0.1.1 reject h=23f0766517233c80 compiler.err.invalid.permits.clause(compiler.misc.must.not.be.same.class,-)@2:28
sealed interface S permits S {}
                        // ^ J14039 permits-itself
