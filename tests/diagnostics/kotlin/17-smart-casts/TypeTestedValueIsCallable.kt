//! expect: none
class Runner {
    operator fun invoke() {}
}

class C(private val task: Any) {
    fun f() {
        if (task is () -> Unit) {
            task()
            this.task()
        }
    }
}

fun g(a: Any, b: Any) {
    if (a is () -> Unit) a()
    if (b is Runner) b()
}
