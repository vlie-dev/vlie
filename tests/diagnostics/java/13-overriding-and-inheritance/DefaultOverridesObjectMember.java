//! verdict: javac 27.0.1.1 reject h=4858ca99588118b4 compiler.err.default.overrides.object.member@3:20 compiler.err.default.overrides.object.member@5:21 compiler.err.default.overrides.object.member@7:17
interface Shape {
    default String toString() { return "shape"; }
//~^ J13019 default-to-string
    default boolean equals(Object other) { return false; }
//~^ J13019 default-equals
    default int hashCode() { return 0; }
//~^ J13019 default-hash-code
}
