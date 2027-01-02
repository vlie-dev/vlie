//! verdict: javac 27.0.1.1 reject h=1b7fcb589c01e806 compiler.err.void.not.allowed.here@2:12
record Bad(void x) {}
//~^ J01072 void-record-component
