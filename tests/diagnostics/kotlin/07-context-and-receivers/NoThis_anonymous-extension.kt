//! tests: K07001 anonymous-extension
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=1acd47f690fd7299
// An anonymous function with a receiver type has `this` and the receiver's
// members, as a named extension function has.
val self = fun String.(): String { return this }
val member = fun String.(n: Int): Int { return length + n }

fun local(): Int {
    val sum = fun Int.(other: Int): Int { return this + other }
    return 1.sum(2) + "a".member(3)
}
