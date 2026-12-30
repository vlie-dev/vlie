//! tests: K10003 suspend-library-function-type-receiver
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=688a10098ecdb1f6
val values: Sequence<Int> = sequence {
    yield(1)
}
