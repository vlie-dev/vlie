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
