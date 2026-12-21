//! expect: none
interface Labeled

enum class Status : Labeled { OPEN, CLOSED }

fun compare(a: Status, b: Status): Boolean = a == b
