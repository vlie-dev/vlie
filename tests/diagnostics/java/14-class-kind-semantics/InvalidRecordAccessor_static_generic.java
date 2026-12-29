//! verdict: javac 27.0.1.1 reject h=a8da2bcc046eec56 compiler.err.invalid.accessor.method.in.record(compiler.misc.accessor.method.must.not.be.static,-)@4:23 compiler.err.invalid.accessor.method.in.record(compiler.misc.accessor.method.must.not.be.generic,-)@6:20
record Point(int x, int y) {
    static final int Z = 0;
    public static int x() { return Z; }
    //~^ J14013 static-accessor
    public <T> int y() { return y; }
    //~^ J14013 generic-accessor
}
