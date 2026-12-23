//! expect: none
//! verdict: kotlinc 2.4.20 accept h=c5f74ea674df2425
val suspending: (suspend String?.(Int) -> Unit)? = null

val contextual: (context(List<Int>) String?.() -> Unit)? = null

val (suspend () -> Unit)?.isMissing: Boolean
    get() = this == null

val (Any)?.isNothing: Boolean
    get() = this == null

fun (() -> Unit)?.orEmpty(): () -> Unit = this ?: {}
