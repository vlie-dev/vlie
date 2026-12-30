//! tests: K06004 catch-parameter-and-this-in-template
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=e7887795bbd3e208
// A catch parameter is in scope in its block and has the type it declares,
// and `$this` in a template is the receiver.
class Reader(val name: String) {
    fun read(): Int = try {
        name.toInt()
    } catch (e: NumberFormatException) {
        println("$this: ${e.message}")
        throw e
    } catch (other: RuntimeException) {
        val cause: Throwable? = other.cause
        throw IllegalStateException("$this", cause ?: other)
    }

    override fun toString(): String = name
}

fun String.quoted(): String = "'$this'"
