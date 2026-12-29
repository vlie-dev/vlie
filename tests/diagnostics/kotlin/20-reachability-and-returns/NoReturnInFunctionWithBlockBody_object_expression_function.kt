interface Source {
    fun value(): Int
}

fun create(): Source = object : Source {
    override fun value(): Int {
        println()
    }
 // ^ K20001 object-expression-function
}
