//! verdict: kotlinc 2.4.20 accept h=86376882626e9531 SENSELESS_COMPARISON@65:9 USELESS_IS_CHECK@96:9 SENSELESS_COMPARISON@143:9
//! tests: K21001 exhaustive-when-assignment
//! expect: none
sealed interface Source {
    object Jvm : Source
    sealed interface Mobile : Source {
        object Android : Mobile
        class Test(val detail: String) : Mobile
    }
}

fun describe(source: Source?): String {
    val detail: String
    val flag: Boolean
    when (source) {
        Source.Jvm, null -> { detail = ""; flag = false }
        Source.Mobile.Android -> { detail = ""; flag = true }
        is Source.Mobile.Test -> { detail = source.detail; flag = true }
    }
    return if (flag) detail else "jvm"
}

enum class Mode { ON, OFF }

fun enumAssignment(mode: Mode): Int {
    val result: Int
    when (mode) {
        Mode.ON -> result = 1
        Mode.OFF -> result = 0
    }
    return result
}

fun booleanAssignment(flag: Boolean): Int {
    val result: Int
    when (flag) {
        true -> result = 1
        false -> result = 0
    }
    return result
}

fun <T : Source> bounded(source: T): String {
    val result: String
    when (source) {
        !is Source.Mobile -> result = "jvm"
        is Source.Mobile -> result = "mobile"
    }
    return result
}

fun <T> intersected(source: T): Int where T : Source, T : Runnable {
    val result: Int
    when (source) {
        Source.Jvm -> result = 1
        is Source.Mobile -> result = 2
    }
    return result
}

fun nullableBoolean(flag: Boolean?): Int {
    val result: Int
    when (flag) {
        is Any -> result = 1
        null -> result = 2
    }
    return result
}

fun nullableString(text: String?): Int {
    val result: Int
    when (text) {
        is CharSequence -> result = 1
        null -> result = 2
    }
    return result
}

sealed interface CompanionSource
class Named : CompanionSource {
    companion object : CompanionSource
}

fun companionAssignment(source: CompanionSource): Int {
    val result: Int
    when (source) {
        Named -> result = 1
        is Named -> result = 2
    }
    return result
}

fun booleanComparable(flag: Boolean): Int {
    val result: Int
    when (flag) {
        is Comparable<*> -> result = 1
    }
    return result
}

fun <T : Source?> definitelyNotNull(source: T & Any): Int {
    val result: Int
    when (source) {
        Source.Jvm -> result = 1
        is Source.Mobile -> result = 2
    }
    return result
}

fun <T : Source> nullableParameter(source: T?): Int {
    val result: Int
    when (source) {
        Source.Jvm -> result = 1
        is Source.Mobile -> result = 2
    }
    return result
}

sealed interface EmptyRoot
sealed interface EmptyIntermediate : EmptyRoot
object Only : EmptyRoot

fun emptyIntermediate(source: EmptyRoot): Int {
    val result: Int
    when (source) {
        Only -> result = 1
    }
    return result
}

object Single
fun singleton(source: Single): Int {
    val result: Int
    when (source) {
        Single -> result = 1
    }
    return result
}

fun nullableNothing(source: Nothing?): Int {
    val result: Int
    when (source) {
        null -> result = 1
    }
    return result
}
