//! language-version: 2.2
//! expect: none
//! tests: K20002 local-property-initializer
//! verdict: kotlinc 2.5.0 accept h=ed5a14456040e45d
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
