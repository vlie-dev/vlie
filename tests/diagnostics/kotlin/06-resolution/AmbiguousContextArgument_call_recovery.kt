//! verdict: kotlinc 2.4.20 reject h=2d0c85a379716fb9 AMBIGUOUS_CONTEXT_ARGUMENT@10:5
//! tests: K06017 recovery-after-context-call
class Logger

context(logger: Logger)
fun log() {}

context(a: Logger, b: Logger)
fun use() {
    log() //~ K06017
    println("done")
}
