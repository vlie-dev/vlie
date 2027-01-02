//! language-version: 2.5
//! tests: K09004 invariant-typealias-type-parameter
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=971aeb6290261286
typealias PlainList<T> = List<T>

class Holder {
    typealias NestedPlain<T> = List<T>
}
