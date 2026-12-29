//! expect: none
//! verdict: kotlinc 2.4.20 accept h=f68fbf9d84a512fa
import kotlin.collections.min as least
import kotlin.collections.maxBy as greatestBy

fun extrema(values: Iterable<Long>) {
    val low: Long = values.least()
    val high: Long = values.greatestBy { it }
}
