//! expect: none
//! verdict: kotlinc 2.4.20 accept h=617b9d303d9152bc
//! tests: K10006 star-projected-for-each
fun List<*>.p() {
    this.forEach { value ->
        val any: Any? = value
        value.hashCode()
    }
}

fun List<*>.implicitReceiver() {
    forEach { value ->
        value.toString()
        value.hashCode()
    }
}

fun Any?.smartCastList() {
    when (this) {
        is List<*> -> this.forEach { value -> value.hashCode() }
        else -> Unit
    }
}

class Holder {
    fun inspect(xs: List<*>) {
        xs.forEach { value ->
            val any: Any? = value
            value.hashCode()
        }
    }
}
