//! verdict: kotlinc 2.4.20 reject h=f2783eb825e7ec04 AMBIGUOUS_CONTEXT_ARGUMENT@11:9
//! tests: K06017 class-method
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
