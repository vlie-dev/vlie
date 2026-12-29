fun test(): String {
    class Local(val msg: String) {
        fun greet() = msg
    }
    return Local("OK").greet()
}
