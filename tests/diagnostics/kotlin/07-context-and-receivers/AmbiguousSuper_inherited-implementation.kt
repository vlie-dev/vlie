//! tests: K07003 inherited-implementation
//! verdict: kotlinc 2.4.20 accept h=0503d41a58cda395
//! expect: none
// The superclass chain only inherits `tags`. The implementation arrives
// through an interface that extends the one overriding it.
interface Tagged {
    fun tags(prefix: String): List<String>
}

interface Modified

abstract class Element

sealed class Member : Element(), Tagged, Modified

abstract class Property : Member()

interface BackedTagged : Tagged {
    override fun tags(prefix: String): List<String> = listOf(prefix)
}

interface BackedModified : Modified, BackedTagged

class BackedProperty : Property(), BackedModified {
    override fun tags(prefix: String): List<String> {
        val inherited: List<String> = super.tags(prefix)
        return inherited
    }
}
