//! language-version: 2.2
//! expect: none
//! tests: K20002 local-property-initializer
//! verdict: kotlinc 2.4.20 accept h=f6cc0713eb02d317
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
