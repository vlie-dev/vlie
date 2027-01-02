//! verdict: javac 27.0.1.1 reject h=aa38b624ff13c056 compiler.err.varargs.must.be.last@2:19
record Bad(int... a, int... b) {
//~^ J02005 two-varargs-in-record
    Bad {}
}
