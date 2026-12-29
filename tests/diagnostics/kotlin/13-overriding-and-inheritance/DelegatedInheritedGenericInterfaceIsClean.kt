//! tests: K13005 delegated-member
//! varies: the delegated interface inherits its abstract members with a type argument.
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=381f7e7b0dd71005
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
