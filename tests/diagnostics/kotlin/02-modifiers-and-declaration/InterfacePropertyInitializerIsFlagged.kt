//! tests: K02027 non-interface-member-in-interface
interface Contract {
    val direct: Int = 1 //~ K02027 interface-property-initializer
    var mutableDirect: Int = 2 //~ K02027 interface-property-initializer
    val fromWhen: Int = when (val local = 1) { //~ K02027 interface-property-initializer
        1 -> local
        else -> 0
    }

    val uninitialized: Int
    val anonymous: Any
        get() = object {
            val member: Int = 1
        }

    class Nested {
        val allowed: Int = 1
    }

    companion object {
        val companionAllowed: Int = 1
    }

    val directAfterAccessor: Int = 4 //~ K02027 interface-property-after-nested-scope
}

class Outer {
    interface NestedInterface {
        val nestedDirect: Int = 3 //~ K02027 interface-property-initializer
    }
}
