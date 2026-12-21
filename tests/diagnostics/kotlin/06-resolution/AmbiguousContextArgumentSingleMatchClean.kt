//! expect: none
class Logger

context(logger: Logger)
fun log() {}

context(a: Logger)
fun f() {
    log()
}
