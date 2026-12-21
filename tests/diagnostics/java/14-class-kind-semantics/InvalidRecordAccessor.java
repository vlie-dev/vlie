//! verdict: javac 25.0.5 reject h=1cbc80b2ac273db8 compiler.err.invalid.accessor.method.in.record(compiler.misc.accessor.return.type.doesnt.match,-)@2:31
record R(int x) { public long x() { return 0; } }
                           // ^ J14013 wrong-return-type
