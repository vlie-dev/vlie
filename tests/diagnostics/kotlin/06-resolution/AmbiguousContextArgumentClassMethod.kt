class Logger

context(logger: Logger)
fun log() {}

class Service {
    context(a: Logger, b: Logger)
    fun run() {
        log()
     // ^^^^^ K06017
    }
}
