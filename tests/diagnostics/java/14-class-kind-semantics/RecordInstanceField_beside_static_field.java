//! verdict: javac 25.0.5 reject h=280113d81571ee59 compiler.err.record.cannot.declare.instance.fields@4:23
record Limits(int value) {
    static final int MAX = 10;
    private final int limit = MAX;
//~^ J14006 final-instance-field
}
