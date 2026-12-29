//! tests: K13005 abstract-delegating-base-subclass
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=80b1bfef882481dd
interface BaseContract {
    fun base(): Int
}

interface DerivedContract<T> : BaseContract {
    fun read(): T
}

interface StringEquals {
    fun equals(other: String): Boolean
}

abstract class DelegatingBase<T>(
    private val delegate: DerivedContract<T>,
) : DerivedContract<T> by delegate {
    override fun base(): Int = 1
}

class ConcreteDerived(delegate: DerivedContract<String>) : DelegatingBase<String>(delegate)

abstract class DelegatingStringEquals(
    private val eq: StringEquals,
) : StringEquals by eq

class ConcreteStringEquals(eq: StringEquals) : DelegatingStringEquals(eq)

abstract class PersistentMap<K, V>(
    private val backing: MutableMap<K, V>,
) : MutableMap<K, V> by backing {
    fun flush() {}
}

class FileToSymbolsMap(backing: MutableMap<String, Int>) : PersistentMap<String, Int>(backing)
