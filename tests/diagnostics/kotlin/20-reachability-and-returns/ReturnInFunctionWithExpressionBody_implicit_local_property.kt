//! language-version: 2.5
//! verdict: kotlinc 2.4.20 reject h=20612d259cc724fb RETURN_IN_FUNCTION_WITH_EXPRESSION_BODY_AND_IMPLICIT_TYPE@6:32
fun implicitLocal(flag: Boolean, x: Unit?) =
    when (flag) {
        true -> {
            val y: Unit = x ?: return //~ K20002 implicit-local-property
            y
        }
        false -> Unit
    }
