//! tests: K13015 outer-name-in-nested-class
//! expect: none
interface T

class Outer<T> {
    class Nested : T

    companion object : T

    object Member : T
}
