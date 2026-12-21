//! expect: none
interface Named {
    val label: String
}

abstract class Widget : Named {
    abstract override val label: String
}
