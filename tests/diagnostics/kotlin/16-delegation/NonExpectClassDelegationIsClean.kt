//! expect: none
interface Named {
    fun name(): String
}

class Delegate : Named {
    override fun name(): String = "d"
}

class Holder(d: Named) : Named by d
