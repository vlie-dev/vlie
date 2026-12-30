//! tests: K11002 implicit-receiver-method-does-not-shadow-extension-property
//! verdict: kotlinc 2.4.21 reject h=48027348bcfbbde1 TOO_MANY_ARGUMENTS@27:23
//! language-version: 2.0
class Box {
    fun take(): String = "ok"
}

class Host {
    fun items(block: () -> Unit) {
        block()
    }
}

val Host.items: Box
    get() = Box()

fun Host.readExtensionProperty(): String {
    fun items(): Int = 1
    val n: Int = items()
    items {}
    return items.take()
}

fun Host.nearMiss(): String {
    fun items(): Int = 1
    items()
    return items.take(1) //~ K11002
}
