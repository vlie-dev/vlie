//! verdict: javac 27.0.1.1 reject h=04291849afe7df7f compiler.err.intf.expected.here@2:54
class Base {} interface Marker {} class D implements Base, Marker {}
                                                  // ^^^^ J14009 class-among-interfaces
