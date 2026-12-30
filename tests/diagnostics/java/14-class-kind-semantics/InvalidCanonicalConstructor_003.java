//! verdict: javac 27.0.1.1 reject h=3861e1205617a8a5 compiler.err.invalid.canonical.constructor.in.record(compiler.misc.canonical,-)@2:24
record Box(Object v) { Box(Object v) throws Error { this.v = v; } }
//~^ J14033 throws-error
