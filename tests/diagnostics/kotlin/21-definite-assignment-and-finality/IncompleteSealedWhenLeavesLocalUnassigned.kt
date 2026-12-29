//! verdict: kotlinc 2.4.20 reject h=4e60b715a303d384 NO_ELSE_IN_WHEN@10:5 UNINITIALIZED_VARIABLE@14:12 NO_ELSE_IN_WHEN@19:5 UNINITIALIZED_VARIABLE@22:12 NO_ELSE_IN_WHEN@29:5 UNINITIALIZED_VARIABLE@33:12
//! tests: K21001 exhaustive-when-assignment
sealed interface Source {
    object Jvm : Source, Marker
    object Android : Source, Marker
}

fun guarded(source: Source, enabled: Boolean): String {
    val detail: String
    when (source) { //~ K22006
        Source.Jvm if enabled -> detail = "jvm"
        Source.Android -> detail = "android"
    }
    return detail //~ K21001
}

fun incomplete(source: Source): String {
    val detail: String
    when (source) { //~ K22006
        Source.Jvm -> detail = "jvm"
    }
    return detail //~ K21001
}

interface Marker

fun <T> nullableBound(source: T): String where T : Source?, T : Marker {
    val detail: String
    when (source) { //~ K22006
        Source.Jvm -> detail = "jvm"
        Source.Android -> detail = "android"
    }
    return detail //~ K21001
}
