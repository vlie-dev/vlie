//! language-version: 2.5
fun implicitLocal(flag: Boolean, x: Unit?) =
    when (flag) {
        true -> {
            val y: Unit = x ?: return //~ K20002 implicit-local-property
            y
        }
        false -> Unit
    }
