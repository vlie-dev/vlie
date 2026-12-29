//! tests: J14021 annotated-class-extends-record
//! verdict: javac 27.0.1.1 reject h=a26464ff1aa4601e compiler.err.invalid.supertype.record@4:1
@SuppressWarnings("serial")
class Tuple extends Record {
//~^ J14021 annotated-class-extends-record
    public boolean equals(Object o) { return false; }
    public int hashCode() { return 0; }
    public String toString() { return ""; }
}
