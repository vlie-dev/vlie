//! tests: J13016 after-failed-parse
//! xlint: overrides
//! verdict: javac 27.0.1.1 reject h=f51567778a926485 compiler.warn.override.equals.but.not.hashcode@6:1 compiler.err.illegal.start.of.expr@12:17
// javac checks `equals` against `hashCode` while it attributes, which it
// never does once the parse failed.
class Point {
//~^ J13016
    @Override
    public boolean equals(Object other) {
        return other == this;
    }
    int x = 1 + ;
//~^ J01008
}
