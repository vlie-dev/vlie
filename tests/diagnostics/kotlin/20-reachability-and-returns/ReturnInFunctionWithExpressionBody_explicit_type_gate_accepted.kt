//! language-version: 2.3
//! expect: none
//! tests: K20002 explicit-type-gate
//! verdict: kotlinc 2.4.20 accept h=2a926f79808504ee REDUNDANT_RETURN@17:21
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
