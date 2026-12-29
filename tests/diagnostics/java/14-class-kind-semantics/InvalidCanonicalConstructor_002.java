//! verdict: javac 27.0.1.1 reject h=28aecb18e516ecc7 compiler.err.invalid.canonical.constructor.in.record(compiler.misc.canonical,-)@2:30
record Point(int a, int b) { Point(int a, int b) throws RuntimeException { this.a = a; this.b = b; } }
//~^ J14033 throws-unchecked-exception
