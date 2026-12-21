//! verdict: javac 25.0.5 reject h=aac4d7c563f9dceb compiler.err.invalid.canonical.constructor.in.record(compiler.misc.canonical,-)@2:24
record Box(Object v) { Box(Object v) throws Error { this.v = v; } }
//~^ J14012 throws-error
