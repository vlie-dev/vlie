//! expect: none
//! tests: K16005 plain-supertype
interface Named {
    fun name(): String
}

expect class Holder : Named
