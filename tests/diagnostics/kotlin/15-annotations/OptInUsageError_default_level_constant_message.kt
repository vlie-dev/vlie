//! verdict: kotlinc 2.4.20 reject h=1fa1be5e461f8a07 OPT_IN_USAGE_ERROR@7:16
// kotlinc 2.4.20: OPT_IN_USAGE_ERROR with the constant message.
const val MESSAGE = "Experimental API"
@RequiresOptIn(MESSAGE)
annotation class Marker
@Marker fun marked() {}
fun caller() = marked()
            // ^^^^^^^^ K15001 default-level-constant-message
