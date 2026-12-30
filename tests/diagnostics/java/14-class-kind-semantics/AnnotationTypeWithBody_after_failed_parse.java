//! tests: J14004 after-failed-parse
//! verdict: javac 27.0.1.1 reject h=de3819824a73bc31 compiler.err.intf.meth.cant.have.body@6:17 compiler.err.illegal.start.of.expr@11:17
// javac rejects an annotation member's body while it attributes, which it
// never does once the parse failed.
@interface Marker {
    int value() { return 1; }
//~^ J14004
}

class Use {
    int x = 1 + ;
//~^ J01008
}
