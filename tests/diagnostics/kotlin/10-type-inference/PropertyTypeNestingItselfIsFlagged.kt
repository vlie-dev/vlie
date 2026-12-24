//! verdict: kotlinc 2.4.20 reject h=c94a7c86df0bcb05 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@5:16 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@6:24 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@8:15 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@9:16 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@12:20 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@16:18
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
