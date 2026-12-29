//! tests: J14009 interfaces-as-additional-bounds
//! expect: none
//! verdict: javac 27.0.1.1 accept h=52dfc11fb07482bd
class Bounds<U> {
    interface Named { }
    static class Base { }

    <T extends Base & Named & Comparable<T>> void take(T value) { }
    <T extends Object & Named> void give(T value) { }
}
