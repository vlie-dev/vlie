//! verdict: kotlinc 2.4.20 reject h=3aba67ee671e2b6f OPT_IN_USAGE_ERROR@18:9
// kotlinc 2.4.20: OPT_IN_USAGE_ERROR on the error-level property only.
import kotlin.RequiresOptIn.Level.ERROR as Fatal
import kotlin.RequiresOptIn.Level.WARNING as Advisory

@RequiresOptIn(level = (Fatal))
annotation class FatalMarker

@RequiresOptIn(level = Advisory)
annotation class AdvisoryMarker

class Api {
    @FatalMarker val fatal: Int = 1
    @AdvisoryMarker val advisory: Int = 2
}

fun caller(api: Api) {
    api.fatal
 // ^^^^^^^^^ K15001 constant-level-property
    api.advisory
}
