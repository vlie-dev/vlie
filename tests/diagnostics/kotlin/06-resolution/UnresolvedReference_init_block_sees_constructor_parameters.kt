//! verdict: kotlinc 2.4.20 accept h=a683c79c6fbd5bb4
//! tests: K06004 init-block-sees-constructor-parameters
//! expect: none
class Named(name: String) {
    val length: Int

    init {
        length = name.length
    }
}

class Parts(vararg parts: String) {
    init {
        val listed: List<String> = parts.toList()
        println(listed.size)
    }
}

class Outer {
    class Nested(count: Int) {
        init {
            require(count >= 0)
        }
    }
}
