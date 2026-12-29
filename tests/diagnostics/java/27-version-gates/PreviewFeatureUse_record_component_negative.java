//! tests: J27022 record-component-of-its-own-type
//! preview: true
//! xlint: preview
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8564a5e48db9d9cb
class Components {
    record Point(int x, Object o, Integer n) {}

    boolean exact(Object o) {
        return o instanceof Point(int x, Object a, Integer n);
    }

    boolean inferred(Object o) {
        return o instanceof Point(var x, var a, var n);
    }

    boolean boxedSupertype(Object o) {
        return o instanceof Point(int x, String s, Number n);
    }
}
