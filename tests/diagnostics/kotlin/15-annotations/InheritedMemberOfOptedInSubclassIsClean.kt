//! tests: K15001 receiver-class-opt-in
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=e3c6a004e056cfb2
@RequiresOptIn(level = RequiresOptIn.Level.ERROR)
annotation class InternalApi

@InternalApi
abstract class Registry {
    fun primary(): String = "primary"
}

@OptIn(InternalApi::class)
class Databases : Registry()

class Manager(private val databases: Databases) {
    @OptIn(InternalApi::class)
    private val anonymous = object : Registry() {}

    fun ofNamedClass(): String = databases.primary()

    fun ofAnonymousObject(): String = anonymous.primary()
}
