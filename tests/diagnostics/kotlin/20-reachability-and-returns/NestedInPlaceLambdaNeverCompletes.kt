//! enable: K20003
//! verdict: kotlinc 2.5.0 reject h=c04453ff886bcd65 UNINITIALIZED_VARIABLE@41:12 NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY@45:86 NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY@48:53 NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY@51:57
// A lambda that its contract runs exactly once and that can't complete
// normally ends the code around it, at any depth.
import kotlin.contracts.ExperimentalContracts
import kotlin.contracts.InvocationKind
import kotlin.contracts.contract

@OptIn(ExperimentalContracts::class)
inline fun once(block: () -> Unit) {
    contract { callsInPlace(block, InvocationKind.EXACTLY_ONCE) }
    block()
}

@OptIn(ExperimentalContracts::class)
inline fun atMostOnce(block: () -> Unit) {
    contract { callsInPlace(block, InvocationKind.AT_MOST_ONCE) }
    block()
}

fun returns(): Int { once { once { return 1 } } }

fun throws(): Int { once { once { throw IllegalStateException() } } }

fun deep(): Int { once { once { once { return 1 } } } }

fun outerLabel(): Int {
    once outer@{ once { return@outer } }
    return 1
}

fun returnsBeyondLabel(): Int { once outer@{ once { return 1 }; return@outer } } //~ K20003

fun repeats(condition: Boolean): Int {
    while (true) { once { once { if (condition) return 1 else continue } } }
}

fun assigned(): Int {
    val value: Int
    once { once { return 1 }; value = 1 } //~ K20003
    return value
        // ^^^^^ K21001
}

fun conditional(condition: Boolean): Int { once { once { if (condition) return 1 } } }
//                                                                                   ^ K20001

fun maybe(): Int { atMostOnce { once { return 1 } } }
//                                                  ^ K20001

fun inner(): Int { once inner@{ once { return@inner } } }
//                                                      ^ K20001
