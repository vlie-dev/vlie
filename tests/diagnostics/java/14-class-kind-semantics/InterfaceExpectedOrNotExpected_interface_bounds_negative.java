//! tests: J14009 interfaces-as-additional-bounds
//! expect: none
//! verdict: javac 25.0.5 accept h=52dfc11fb07482bd
class Bounds<U> {
    interface Named { }
    static class Base { }

    <T extends Base & Named & Comparable<T>> void take(T value) { }
    <T extends Object & Named> void give(T value) { }
}
