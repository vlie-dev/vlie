//! verdict: kotlinc 2.4.20 reject h=2cb0b3b8394cb167 SMARTCAST_IMPOSSIBLE@6:52
class RequiredBox(var value: String?)
fun acceptRequired(optional: String?, required: String) {}

fun namedRequired(b: RequiredBox) {
    if (b.value != null) acceptRequired(required = b.value, optional = null)
                                                // ^ K17001 non-null-parameter
}
