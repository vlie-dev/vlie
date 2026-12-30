//! language-version: 2.3
//! expect: none
//! tests: K20002 explicit-type-gate
//! verdict: kotlinc 2.5.0 accept h=f95e2e5123362e55 REDUNDANT_RETURN@17:21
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
