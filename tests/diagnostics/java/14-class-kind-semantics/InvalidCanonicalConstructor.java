//! verdict: javac 27.0.1.1 reject h=903183aafee1aede compiler.err.invalid.canonical.constructor.in.record(compiler.misc.canonical,-)@2:19
record R(int x) { R(int x) throws Exception { this.x = x; } }
//~^ J14033 throws-checked-exception
