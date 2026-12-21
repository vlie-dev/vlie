//! expect: none
class Logger

context(Logger)
fun log() {}

context(Logger)
fun f() {
    log()
}
