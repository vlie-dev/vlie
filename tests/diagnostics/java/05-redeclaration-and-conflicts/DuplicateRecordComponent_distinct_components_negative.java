//! tests: J05014 distinct-components
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c5d3c5baede6a077
record Point(int x, int y) {
    record Nested(int x) { }
}
