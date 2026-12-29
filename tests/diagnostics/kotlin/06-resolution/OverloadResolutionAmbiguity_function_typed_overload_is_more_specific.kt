//! verdict: kotlinc 2.4.20 accept h=0a39a7398e5d3e4b
//! tests: K06008 function-typed-overload-is-more-specific
//! expect: none
class Stubbing<T>

fun <T> whenever(methodCall: T): Stubbing<T> = Stubbing()

fun <T> whenever(methodCall: suspend () -> T): Stubbing<T> = Stubbing()

fun <T> given(methodCall: T): Stubbing<T> = Stubbing()

fun <T> given(methodCall: () -> T): Stubbing<T> = Stubbing()

open class Service {
    open fun name(): String = ""
}

class Task : () -> String {
    override fun invoke(): String = ""
}

fun <T> run(block: () -> T): T = block()

fun suspendLambda(service: Service): Stubbing<String> = whenever { service.name() }

fun lambda(service: Service): Stubbing<String> = given { service.name() }

fun value(service: Service): Stubbing<String> = given(service.name())

fun literal(): Stubbing<Int> = given(1)

fun functionClass(task: Task): Stubbing<String> = given(task)

fun <F : () -> Int> boundedByFunction(block: F): Int = run(block)
