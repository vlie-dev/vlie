//! tests: J13019 overloads-and-abstract-redeclarations
//! expect: none
//! verdict: javac 27.0.1.1 accept h=18aa09d0851a8645
interface Shape {
    default String toString(int indent) { return "shape"; }
    default boolean equals(Shape other) { return false; }
    String toString();
    int hashCode();
}
