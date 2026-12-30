//! tests: K06008 explicit-generic-callback-tower
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=183cbb04d76cff05
//! language-version: 2.0
class Host {
    fun run(block: () -> Unit) { block() }
    fun bare(): List<String> = run<List<String>> { emptyList() }
}

fun <T> Host.run(block: () -> T): T = block()

fun explicit(host: Host): List<String> = host.run<List<String>> { emptyList() }

class Factory<T>(val block: () -> T)
fun constructor(): Factory<List<String>> = Factory<List<String>> { emptyList() }

fun <T> choose(block: () -> T): T = block()

fun localScope(): List<String> {
    fun choose(block: () -> Unit) { block() }
    return choose<List<String>> { emptyList() }
}

class Invoker {
    operator fun <T> invoke(block: () -> T): T = block()
}

fun <T> invokeChoice(block: (Int) -> T): T = block(0)

fun nominalLocal(): List<String> {
    val invokeChoice = Invoker()
    return invokeChoice<List<String>> { emptyList() }
}

class StringInvoker {
    operator fun <T> invoke(block: (String) -> T): T = block("value")
}

fun typedNominalLocal(): List<String> {
    val invokeChoice = StringInvoker()
    return invokeChoice<List<String>> { listOf(it.uppercase()) }
}

class ReceiverChoice {
    fun <T> invokeChoice(block: (Int) -> T): T = block(0)
}

fun literalReceiverScope(): List<String> {
    val invokeChoice = StringInvoker()
    return with(ReceiverChoice()) {
        invokeChoice<List<String>> { listOf(it.uppercase()) }
    }
}

fun nonInvokableLocal(): List<String> {
    val invokeChoice = 1
    return invokeChoice<List<String>> { listOf(it.toString()) }
}
