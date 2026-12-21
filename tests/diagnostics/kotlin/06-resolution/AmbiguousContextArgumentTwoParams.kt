class Logger

context(logger: Logger)
fun log() {}

context(a: Logger, b: Logger)
fun f() {
    log()
 // ^^^^^ K06017
}
