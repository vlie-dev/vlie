//! expect: none
//! verdict: kotlinc 2.5.0 accept h=617b9d303d9152bc RETURN_VALUE_NOT_USED_COERCION@7:15 RETURN_VALUE_NOT_USED@13:15 RETURN_VALUE_NOT_USED_COERCION@14:15 RETURN_VALUE_NOT_USED_COERCION@20:53 RETURN_VALUE_NOT_USED_COERCION@29:19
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
