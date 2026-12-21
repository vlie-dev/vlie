//! verdict: javac 25.0.5 reject h=6729ec6ce374e209 compiler.err.invalid.canonical.constructor.in.record(compiler.misc.canonical,-)@2:19
record R(int x) { R(int x) throws Exception { this.x = x; } }
//~^ J14012 throws-checked-exception
