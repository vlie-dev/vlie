//! expect: none
// An override's return type is the overridden function's, so a `throw` body
// needs no explicit return type, in a named class or an object expression.
interface Failing { fun failure(): String }
class Thrower : Failing { override fun failure() = throw IllegalStateException() }
class Outer {
    class Nested {
        val impl = object : Failing { override fun failure() = throw IllegalStateException() }
    }
}
