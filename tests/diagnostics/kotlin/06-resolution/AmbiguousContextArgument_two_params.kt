//! verdict: kotlinc 2.4.20 reject h=6e92fd7b5db49dde AMBIGUOUS_CONTEXT_ARGUMENT@10:5
//! tests: K06017 two-params
class Logger

context(logger: Logger)
fun log() {}

context(a: Logger, b: Logger)
fun f() {
    log()
 // ^^^^^ K06017
}
