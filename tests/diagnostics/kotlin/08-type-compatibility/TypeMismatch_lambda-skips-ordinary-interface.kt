//! verdict: kotlinc 2.4.20 accept h=f8654712d0778fc6
//! tests: K08001 lambda-skips-ordinary-interface
//! expect: none
// An overload taking a Kotlin interface declared without `fun` takes no
// lambda, so the call picks the function-type overload and its result.
interface Handler {
    fun handle(value: String): Int
}

class Service {
    fun value(handler: Handler): Int = 0
    fun value(handler: (String) -> Int): String = ""
}

fun f(service: Service) {
    val implicit: String = service.value { v -> v.length }
    val explicit: String = service.value { v: String -> v.length }
}
