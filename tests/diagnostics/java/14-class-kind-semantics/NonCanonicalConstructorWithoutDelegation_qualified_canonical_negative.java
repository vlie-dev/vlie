//! tests: J14026 canonical-constructor-written-with-other-names
//! expect: none
//! verdict: javac 27.0.1.1 accept h=214735f919379376
// A record's canonical constructor is told from its other constructors by
// its parameters' erased types (JLS 8.10.4), however they are written: a
// qualified name, an imported one and a varargs parameter for a varargs
// component are its components' types, so the constructor neither delegates
// nor breaks the canonical rules, and an accessor whose return type is
// written qualified matches its component.
import java.util.List;

record Point(java.lang.String name, List<String> parts, int... values) {
    Point(String name, java.util.List<String> parts, int... values) {
        this.name = name;
        this.parts = parts;
        this.values = values;
    }

    public String name() {
        return name;
    }

    public java.util.List<String> parts() {
        return parts;
    }
}
