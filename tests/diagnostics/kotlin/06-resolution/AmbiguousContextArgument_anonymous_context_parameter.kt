//! verdict: kotlinc 2.4.20 accept h=84b17ccf4bca3ce9
//! tests: K06017 anonymous-context-parameter
//! expect: none
class Logger

context(_: Logger)
fun log() {}

context(_: Logger)
fun f() {
    log()
}
