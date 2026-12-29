//! verdict: javac 27.0.1.1 reject h=0ff60edd0d621473 compiler.err.invalid.accessor.method.in.record(compiler.misc.method.must.be.public,-)@2:23
record P(int n) { int n() { return 0; } }
                   // ^ J14013 not-public
