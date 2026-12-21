//! tests: J05008 method-type-parameter-shadows-a-class-one
//! expect: none
//! verdict: javac 25.0.5 accept h=1ad628f38b4ebac4
class Pair<T, U> {
    <T> T first(T value) { return value; }
}
