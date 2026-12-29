//! tests: K13006 beside-delegate
//! tests: K13006 two-delegates
//! varies: the conflict is between other interfaces, or between two delegates.
//! verdict: kotlinc 2.4.20 reject h=c0e4819571f95249 MANY_INTERFACES_MEMBER_NOT_IMPLEMENTED@29:1 MANY_IMPL_MEMBER_NOT_IMPLEMENTED@32:1
interface Named {
    fun name()
}

interface Titled {
    fun name()
}

interface Left {
    fun draw() {}
}

interface Right {
    fun draw() {}
}

interface Defaulted {
    fun name() {}
}

open class Concrete {
    open fun name() {}
}

class OtherInterfaces(named: Named) : Named by named, Left, Right
//    ^^^^^^^^^^^^^^^ K13006 beside-delegate

class TwoDelegates(named: Named, titled: Titled) : Named by named, Titled by titled
//    ^^^^^^^^^^^^ K13006 two-delegates

class Resolved(named: Named, titled: Titled) : Named by named, Titled by titled {
    override fun name() {}
}

class BesideDefault(named: Named) : Named by named, Defaulted

class BesideSuperclass(named: Named) : Concrete(), Named by named
