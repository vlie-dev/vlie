//! language-version: 2.2
//! expect: none
fun explicit(flag: Boolean, x: Boolean?): Boolean =
    when (flag) {
        true -> {
            val y: Boolean = x ?: return false
            y
        }
        false -> true
    }

fun implicitLocal(flag: Boolean, x: Unit?) =
    when (flag) {
        true -> {
            val y: Unit = x ?: return
            y
        }
        false -> Unit
    }
