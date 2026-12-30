//! at: K01064@20:9 K01061@20:15 K07003@24:15 K07004@32:24 K01022@33:9 K07004@33:23 K01022@39:1 K07001@42:13 K07002@43:5 K01064@47:5 K01061@47:11
//! verdict: kotlinc 2.4.20 reject h=c802df705180f95f SUPER_IS_NOT_AN_EXPRESSION@20:9 SYNTAX@20:15 AMBIGUOUS_SUPER@24:9 INACCESSIBLE_OUTER_CLASS_RECEIVER@32:24 SYNTAX@32:30 INACCESSIBLE_OUTER_CLASS_RECEIVER@33:23 SYNTAX@38:23 NO_THIS@42:13 SUPER_NOT_AVAILABLE@43:5 SUPER_IS_NOT_AN_EXPRESSION@47:5 SYNTAX@47:11
//! tests: K07002 super-without-selector
//! tests: K07001 syntax-recovery
//! tests: K07002 syntax-recovery
//! tests: K07003 syntax-recovery
//! tests: K07004 syntax-recovery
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
