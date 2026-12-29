//! tests: J27011 primitive-record-component-and-array-test
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1d331d66f9340a84
class T {
    record R(int x) {}
    boolean f(Object o) { return o instanceof R(int x) && x > 0; }
    boolean g(Object o) { return o instanceof int[]; }
}
