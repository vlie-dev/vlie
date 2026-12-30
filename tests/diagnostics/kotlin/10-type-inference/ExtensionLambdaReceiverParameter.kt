//! tests: K08001 extension-lambda-receiver-parameter
//! tests: K10006 extension-lambda-receiver-parameter
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=91f67991e2a04005
fun check(flag: Boolean) {
    val one: String.() -> String = if (flag) { { receiver -> receiver } } else { { this } }
    val two: String.(Int) -> String = if (flag) {
        { receiver, number -> receiver + number }
    } else {
        { number -> this + number }
    }
}
