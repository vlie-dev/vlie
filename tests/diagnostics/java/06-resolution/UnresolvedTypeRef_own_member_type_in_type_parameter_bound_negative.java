//! tests: J06007 own-member-type-in-type-parameter-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e28e45d1d2516faf
// near miss: a local class's type parameter bound names the local class
// `Inner` declared before it in the block, which its own member type of the
// same name doesn't hide there (JLS 6.3).
class Holder {
    void method() {
        class Inner {}
        class Local<T extends Inner> {
            class Inner {}
        }
    }
}
