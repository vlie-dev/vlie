//! verdict: javac 25.0.5 reject h=ec8d859d7bb4d3fe compiler.err.invalid.canonical.constructor.in.record(compiler.misc.canonical,-)@2:30
record Point(int a, int b) { Point(int a, int b) throws RuntimeException { this.a = a; this.b = b; } }
//~^ J14012 throws-unchecked-exception
