//! verdict: kotlinc 2.4.20 accept h=045b180f188e380e
//! expect: none
package example

interface Greeter

open class Holder(val value: Any)

class Delegating : Greeter by Impl(), Holder(Token()) {
    class Impl : Greeter

    class Token

    val token: Token = Token()
}

class Keyed {
    val key: Key? = null

    companion object {
        class Key
    }
}
