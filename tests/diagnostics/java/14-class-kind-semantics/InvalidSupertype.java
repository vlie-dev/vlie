//! verdict: javac 27.0.1.1 reject h=8f416bc554081c31 compiler.err.invalid.supertype.record@2:1 compiler.err.enum.no.subclassing@11:1
class Tuple extends Record {
//~^ J14021 class-extends-record
    public boolean equals(Object o) { return false; }

    public int hashCode() { return 0; }

    public String toString() { return ""; }
}

class Colors extends Enum<Colors> {}
//~^ J14021 class-extends-enum
