//! language-version: 2.4
//! expect: none
//! tests: K20002 implicit-local-property
//! verdict: kotlinc 2.5.0 accept h=5290db10f031f341 RETURN_IN_FUNCTION_WITH_EXPRESSION_BODY_WARNING@8:32
fun implicitLocal(flag: Boolean, x: Unit?) =
    when (flag) {
        true -> {
            val y: Unit = x ?: return
            y
        }
        false -> Unit
    }
