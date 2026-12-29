//! verdict: kotlinc 2.4.20 accept h=29c31e8794063a75
//! tests: K06017 single-match
//! expect: none
class Logger

context(logger: Logger)
fun log() {}

context(a: Logger)
fun f() {
    log()
}
