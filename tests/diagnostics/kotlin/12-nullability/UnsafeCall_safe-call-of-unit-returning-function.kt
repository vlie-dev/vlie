//! verdict: kotlinc 2.4.20 accept h=95ce912084d6574d
//! tests: K12004 safe-call-of-unit-returning-function
//! expect: none
class Logger {
    fun log(message: String) {}
}

fun plain(logger: Logger) {
    logger.log("hi")
}

fun f(logger: Logger?) {
    logger?.log("hi")
}
