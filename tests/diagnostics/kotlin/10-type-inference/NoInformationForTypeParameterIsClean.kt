//! expect: none
fun <T> identity(x: T): T = x

fun useIdentity() {
    val z = identity(5)
}
