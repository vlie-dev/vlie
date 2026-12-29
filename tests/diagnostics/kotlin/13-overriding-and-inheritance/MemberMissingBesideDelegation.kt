//! tests: K13005 beside-delegate
//! varies: the missing member is of another interface or of the superclass, not of the delegated interface.
//! verdict: kotlinc 2.4.20 reject h=8310dfe2fcb43dbb ABSTRACT_MEMBER_NOT_IMPLEMENTED@20:1 ABSTRACT_CLASS_MEMBER_NOT_IMPLEMENTED@23:1
interface Named {
    fun name()

    fun <T : Comparable<T>> sorted(value: T)
}

interface Sized {
    fun size()
}

abstract class Base {
    abstract fun name()

    abstract fun size()
}

class OfInterface(named: Named) : Named by named, Sized
//    ^^^^^^^^^^^ K13005 beside-delegate

class OfSuperclass(named: Named) : Base(), Named by named
//    ^^^^^^^^^^^^ K13005 beside-delegate

class Overridden(named: Named) : Base(), Named by named {
    override fun size() {}
}

class SameMember(named: Named) : Named by named, Other

interface Other {
    fun name()
}

abstract class Unfinished(named: Named) : Named by named, Sized
