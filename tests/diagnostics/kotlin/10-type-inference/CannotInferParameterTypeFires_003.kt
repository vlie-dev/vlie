class Holder {
    fun store() {
        val h = { y -> y }
               // ^ K10006
    }
}
