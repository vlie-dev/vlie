//! language-version: 2.3
//! expect: none
fun testExprBodyReturn(flag: Boolean, x: Boolean?): Boolean =
    when (flag) {
        true -> {
            val y: Boolean = x ?: return false
            y
        }
        false -> true
    }

fun directBranch(flag: Boolean): Int =
    if (flag) return 5 else 0

fun direct(): Int = return 42
