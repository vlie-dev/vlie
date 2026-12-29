//! tests: K14018 interface
//! expect: none
interface Named {
    val label: String
}

enum class Color : Named {
    RED;

    override val label: String
        get() = "r"
}
