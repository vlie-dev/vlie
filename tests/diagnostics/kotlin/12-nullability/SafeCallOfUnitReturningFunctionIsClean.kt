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
