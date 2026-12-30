//! expect: none
//! tests: K23001 user-subclass
//! tests: K23001 type-parameter
class MyError : RuntimeException()

fun f() {
    throw MyError()
}

fun <T : Throwable> g(t: T) {
    throw t
}

fun h() {
    try {
        println()
    } catch (e: MyError) {
        throw e
    } catch (e: Exception) {
        throw e
    }
}
