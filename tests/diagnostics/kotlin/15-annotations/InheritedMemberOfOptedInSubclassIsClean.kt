//! expect: none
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
