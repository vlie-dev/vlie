//! tests: J15034 single-value-for-array-element
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4fd29d906fa18dd4
@interface Counts { int[] value(); }
class Holder {
    @Counts(1) void single() {}
    @Counts({}) void empty() {}
    @Counts({1, 2,}) void trailing() {}
}
