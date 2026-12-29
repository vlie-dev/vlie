//! verdict: javac 27.0.1.1 reject h=f15c3529686ef54d compiler.err.invalid.accessor.method.in.record(compiler.misc.accessor.method.cant.throw.exception,-)@2:30
record Q(int v) { public int v() throws Exception { return 0; } }
                          // ^ J14013 declares-throws
