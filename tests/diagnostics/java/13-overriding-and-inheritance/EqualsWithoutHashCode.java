//! tests: J13016 equals-without-hash-code
//! xlint: overrides
//! verdict: javac 27.0.1.1 accept h=dd3e4f7affae3372 compiler.warn.override.equals.but.not.hashcode@4:1
class Point {
//~^ J13016 equals-without-hash-code
    @Override
    public boolean equals(Object other) {
        return other == this;
    }
}
