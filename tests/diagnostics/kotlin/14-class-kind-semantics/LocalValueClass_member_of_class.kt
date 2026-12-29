//! expect: none
//! tests: K14020 member-of-class
//! tests: K14023 nested
class Outer {
    @JvmInline
    value class Id(val v: Int)
}
