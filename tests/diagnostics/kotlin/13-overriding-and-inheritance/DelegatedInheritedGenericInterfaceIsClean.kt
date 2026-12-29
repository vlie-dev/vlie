//! tests: K13005 delegated-member
//! varies: the delegated interface inherits its abstract members with a type argument.
//! expect: none
interface Source<T> {
    fun next(): T

    fun accept(value: T)
}

interface Strings : Source<String>

open class Forwarding(strings: Strings) : Strings by strings

class Counting(strings: Strings) : Forwarding(strings) {
    override fun accept(value: String) {
        super.accept(value + super.next())
    }
}
