//! tests: K14001 one-per-class
//! expect: none
class Outer {
    companion object

    class Nested {
        companion object
    }
}
