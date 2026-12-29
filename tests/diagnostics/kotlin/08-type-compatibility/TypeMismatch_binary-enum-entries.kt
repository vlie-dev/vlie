//! verdict: kotlinc 2.4.20 reject h=0a5d3e30d3144e82 INITIALIZER_TYPE_MISMATCH@8:21
//! tests: K08001 binary-enum-entries
import kotlin.annotation.AnnotationRetention
import kotlin.enums.EnumEntries

fun check() {
    val all: EnumEntries<AnnotationRetention> = AnnotationRetention.entries
    val bad: String = AnnotationRetention.entries[0] //~ K08001
}
