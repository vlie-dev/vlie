//! verdict: kotlinc 2.5.0 accept h=4ab4c33fe435d9c2
//! tests: K10003 argument-informs-variable
//! expect: none
fun <T> identity(x: T): T = x

fun useIdentity() {
    val z = identity(5)
}
