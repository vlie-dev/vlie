//! tests: K15001 property-and-delegate-opt-in
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=966832268382ae9b
@RequiresOptIn(level = RequiresOptIn.Level.ERROR)
annotation class InternalApi

@InternalApi
fun makeInternal(): Int = 42

class Holder {
    @OptIn(InternalApi::class)
    val cached: Int by lazy { makeInternal() }

    @OptIn(InternalApi::class)
    val direct: Int = makeInternal()

    @property:OptIn(InternalApi::class)
    val explicitProp: Int = makeInternal()

    @OptIn(InternalApi::class)
    val lambda: () -> Int = { makeInternal() }

    fun localOptIn(): Int {
        @OptIn(InternalApi::class)
        val local = makeInternal()
        return local + @OptIn(InternalApi::class) makeInternal()
    }
}
