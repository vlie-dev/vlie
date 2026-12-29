//! tests: K14011 private-constructor
//! expect: none
enum class E private constructor(val n: Int) {
    A(1)
}
