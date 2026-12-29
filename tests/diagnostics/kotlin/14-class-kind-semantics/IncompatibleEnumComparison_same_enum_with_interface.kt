//! expect: none
//! tests: K14030 same-enum-with-interface
interface Labeled

enum class Status : Labeled { OPEN, CLOSED }

fun compare(a: Status, b: Status): Boolean = a == b
