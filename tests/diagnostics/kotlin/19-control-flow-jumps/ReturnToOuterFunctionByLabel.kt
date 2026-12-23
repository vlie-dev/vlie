//! verdict: kotlinc 2.4.20 reject h=fb63073ba5d3f5c4 RETURN_NOT_ALLOWED@11:13 RETURN_NOT_ALLOWED@12:15 RETURN_NOT_ALLOWED@13:19 RETURN_NOT_ALLOWED@18:9 RETURN_NOT_ALLOWED@25:13
inline fun now(block: () -> Unit) = block()
inline fun crossed(crossinline block: () -> Unit) = block()
fun later(block: () -> Unit) {}

fun inlined() {
    now { return@inlined }
}

fun stored() {
    later { return@stored } //~ K19009 not-inlined
    crossed { return@stored } //~ K19009 crossinline
    val value = { return@stored } //~ K19009 stored-lambda
}

fun local() {
    fun inner() {
        return@local //~ K19009 local-function
    }
}

fun member() {
    object {
        fun inner() {
            return@member //~ K19009 member-of-an-object
        }
    }
}
