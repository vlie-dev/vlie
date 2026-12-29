//! tests: K15001 property-use-site-target-opt-in
//! verdict: kotlinc 2.4.20 reject h=49f6a4e7d0e35d12 OPT_IN_USAGE_ERROR@11:26 OPT_IN_USAGE_ERROR@19:32
@RequiresOptIn(level = RequiresOptIn.Level.ERROR)
annotation class InternalApi

@InternalApi
fun makeInternal(): Int = 42

class Holder {
    @get:OptIn(InternalApi::class)
    val initFails: Int = makeInternal()
                      // ^^^^^^^^^^^^^^ K15001

    @get:OptIn(InternalApi::class)
    val getterClean: Int
        get() = makeInternal()

    @set:OptIn(InternalApi::class)
    var setterInitFails: Int = makeInternal()
                            // ^^^^^^^^^^^^^^ K15001

    @set:OptIn(InternalApi::class)
    var setterClean: Int = 0
        set(value) {
            field = value + makeInternal()
        }
}
