//! verdict: kotlinc 2.4.20 reject h=22a2b03f5b680cac UNRESOLVED_REFERENCE_WRONG_RECEIVER@56:9 ARGUMENT_TYPE_MISMATCH@56:9 UNRESOLVED_REFERENCE_WRONG_RECEIVER@64:9 ARGUMENT_TYPE_MISMATCH@64:9 UNRESOLVED_REFERENCE_WRONG_RECEIVER@72:9 ARGUMENT_TYPE_MISMATCH@72:9 ARGUMENT_TYPE_MISMATCH@72:9 INITIALIZER_TYPE_MISMATCH@80:29 UNRESOLVED_REFERENCE_WRONG_RECEIVER@88:9 ARGUMENT_TYPE_MISMATCH@88:9 UNRESOLVED_REFERENCE_WRONG_RECEIVER@96:9 ARGUMENT_TYPE_MISMATCH@96:9 UNRESOLVED_REFERENCE_WRONG_RECEIVER@104:9 ARGUMENT_TYPE_MISMATCH@104:9 ARGUMENT_TYPE_MISMATCH@104:9
// An extension on `Sink<String>` makes the builder's type variable equal to
// `String`. The calls after it need that very type, and the calls before it
// must have left it possible.
interface Sink<T : Any> {
    fun put(value: T)

    fun putAll(values: MutableList<T>)
}

fun Sink<String>.sendText() {}

fun Sink<Int>.sendInt() {}

fun Sink<Long>.sendLong() {}

fun Sink<Double>.sendDouble() {}

fun <E : Comparable<E>> Sink<E>.sorted() {}

fun <E : Any> Sink<E>.send(value: E) {}

fun <T : Any> drain(block: Sink<T>.() -> Unit): List<T> = TODO()

fun agreed(): Int = drain {
    sendText()
    put("")
    sendText()
}.first().length

fun widened(): List<Any> = drain {
    send(1)
    send("")
}

// An integer literal takes the integer type that a later call asks for.
fun literals(): List<List<Long>> = listOf(
    drain {
        put(1)
        sendLong()
    },
    drain {
        putAll(mutableListOf(1))
        sendLong()
    },
    drain {
        put(1)
        sorted()
        sendLong()
    },
)

fun otherLiteral() {
    drain {
        put(1)
        sendDouble()
     // ^^^^^^^^^^^^ K06011
    }
}

fun integerValue(value: Int) {
    drain {
        put(value)
        sendLong()
     // ^^^^^^^^^^ K06011
    }
}

fun conflictingReceivers() {
    drain {
        sendText()
        sendInt()
     // ^^^^^^^ K06011
    }
}

fun fixedReceiver() {
    drain {
        sendText()
        val sink: Sink<Int> = this
                           // ^^^^ K08001
    }
}

fun argumentBeforeReceiver() {
    drain {
        put(1)
        sendText()
     // ^^^^^^^^ K06011
    }
}

fun solvedBeforeReceiver() {
    drain {
        send(1)
        sendText()
     // ^^^^^^^^ K06011
    }
}

fun invariantArgument(values: MutableList<Int>) {
    drain {
        putAll(values)
        sendText()
     // ^^^^^^^^ K06011
    }
}
