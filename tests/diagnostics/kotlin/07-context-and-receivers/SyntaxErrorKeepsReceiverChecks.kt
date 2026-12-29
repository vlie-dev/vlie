//! at: K01064@15:9 K01061@15:15 K07003@19:15 K07004@27:24 K07004@28:23 K01022@34:1 K07001@37:13 K07002@38:5 K01064@42:5 K01061@42:11
//! verdict: kotlinc 2.4.20 reject h=c802df705180f95f SUPER_IS_NOT_AN_EXPRESSION@15:9 SYNTAX@15:15 AMBIGUOUS_SUPER@19:9 INACCESSIBLE_OUTER_CLASS_RECEIVER@27:24 SYNTAX@27:30 INACCESSIBLE_OUTER_CLASS_RECEIVER@28:23 SYNTAX@33:23 NO_THIS@37:13 SUPER_NOT_AVAILABLE@38:5 SUPER_IS_NOT_AN_EXPRESSION@42:5 SYNTAX@42:11
// `super.` with no member names no supertype's member, so it's no ambiguity.
// Each receiver error outside the recovered expression is still reported.
interface First {
    fun run() {}
}

interface Second {
    fun run() {}
}

class Both : First, Second {
    override fun run() {
        super.
    }

    fun other() {
        super.run()
    }
}

class Outer {
    val size = 1

    class Nested {
        fun broken() = size +
        fun other() = size
    }
}

fun broken() {
    val pending: Int =
}

fun noReceiver() {
    println(this)
    super.toString()
}

fun noSupertype() {
    super.
}
