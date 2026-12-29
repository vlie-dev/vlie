//! verdict: kotlinc 2.4.20 accept h=0785a60f1470f5d6
//! expect: none
//! tests: K20001 exhaustive-when-return
sealed interface Source {
    object Jvm : Source
    object Android : Source
}

fun describe(source: Source): String {
    when (source) {
        Source.Jvm -> return "jvm"
        Source.Android -> return "android"
        Source.Jvm if false -> return "extra"
    }
}

fun reachableContinuation(source: Source) {
    when (source) {
        Source.Jvm -> return
        Source.Android -> println("android")
    }
    println("reachable")
}
