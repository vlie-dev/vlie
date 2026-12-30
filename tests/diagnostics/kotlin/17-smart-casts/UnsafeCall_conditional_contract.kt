fun run(block: () -> Unit) {}

fun lambda(x: String?) {
    run { x!! }
    x.length //~ K12004 lambda
}

fun fallback(a: String?, x: String?) {
    a ?: x!!
    x.length //~ K12004 elvis
}

class Receiver {
    fun consume(value: String) {}
}

fun safe(r: Receiver?, x: String?) {
    r?.consume(x!!)
    x.length //~ K12004 safe-call
}

fun arm(c: Boolean, x: String?) {
    when (c) {
        true -> x!!
        else -> x.length //~ K12004 sibling
    }
    x.length //~ K12004 after-when
}

fun caught(x: String?) {
    try {
        x!!
    } catch (e: Exception) {
        x.length //~ K12004 catch
    }
    x.length //~ K12004 after-try
}

fun contract(a: String?, x: String?) {
    a ?: checkNotNull(x)
    x.length //~ K12004 conditional-contract
}

fun shortCircuit(c: Boolean, x: String?) {
    val ok = c && x!!.isEmpty()
    x.length //~ K12004 short-circuit
}

fun emptyWhen(x: String?) {
    if (x == null) when {}
    x.length //~ K12004 empty-when-completes
}

fun catchAfterWrite(initial: String?, value: String?) {
    var x = initial
    if (x == null) return
    try {
        x = value
        x!!
    } catch (e: Exception) {
        x.length //~ K12004 exceptional-write
    }
    x.length //~ K12004 caught-write
}

fun siblingAfterWrite(initial: String?, c: Boolean) {
    var x = initial
    if (x == null) return
    when (c) {
        true -> x = null
        else -> x.length
    }
    x.length //~ K12004 arm-write
}

fun siblingCatch(initial: String?) {
    var x = initial
    if (x == null) return
    try {
        throw Exception()
    } catch (e: IllegalArgumentException) {
        x = null
    } catch (e: Exception) {
        x.length
    }
    x.length //~ K12004 catch-write
}

fun finallyAfterWrite(initial: String?, value: String?) {
    var x = initial
    if (x == null) return
    try {
        x = value
        x!!
    } finally {
        x.length //~ K12004 finally-write
    }
}

fun whenConditionWrite(initial: String?, c: Boolean) {
    var x = initial
    if (x == null) return
    when {
        if (c) { x = null; false } else false -> {}
        else -> x.length //~ K12004 when-condition-write
    }
}

fun loopWhenConditionWrite(initial: String?, c: Boolean, d: Boolean) {
    var x = initial
    if (x == null) return
    while (c) {
        x.length //~ K12004 loop-when-condition-write
        when {
            if (d) { x = null; false } else false -> {}
        }
    }
}
