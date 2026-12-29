//! expect: none
//! verdict: kotlinc 2.4.20 accept h=cf76ee9a172f027c
import kotlin.annotation.AnnotationRetention

val AnnotationRetention.entries: Int get() = 1
val n: Int = AnnotationRetention.BINARY.entries
class Registry {
    val entries: List<String> = listOf("a")
    fun LazyThreadSafetyMode.first(): String = entries[0]
}
val month: java.time.Month = java.time.Month.JANUARY
