//! tests: K10001 anonymous-function
//! tests: K10001 lambda
//! tests: K10001 member
//! tests: K10001 mutual-first
//! tests: K10001 mutual-second
//! tests: K10001 read
//! verdict: kotlinc 2.4.20 reject h=c94a7c86df0bcb05 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@11:16 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@12:24 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@14:15 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@15:16 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@18:20 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@22:18
// The type of each value holds the property's own type, so it has none.
fun <T> box(value: T): Array<out T> = TODO()

val lambda = { lambda } //~ K10001 lambda
val function = fun() = function //~ K10001 anonymous-function

val first = { second } //~ K10001 mutual-first
val second = { first } //~ K10001 mutual-second

class C {
    val member = { member } //~ K10001 member
}

fun read() {
    val copy = { lambda } //~ K10001 read
}
