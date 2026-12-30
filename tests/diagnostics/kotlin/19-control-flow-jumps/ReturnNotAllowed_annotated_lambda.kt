//! tests: K19010 annotated-lambda
//! tests: K19009 annotated-lambda
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=36268027ebb12b03
@Target(AnnotationTarget.EXPRESSION, AnnotationTarget.FUNCTION)
@Retention(AnnotationRetention.SOURCE)
annotation class Mark(val v: Int = 0)
fun find(list: List<Int>): Int {
    list.forEach @Mark { if (it > 1) return it }
    list.forEach(@Mark(1) { if (it > 1) return it })
    list.forEach named@{ if (it > 1) return@named }
    for (i in list) { run @Mark { if (i > 2) break } }
    return 0
}
