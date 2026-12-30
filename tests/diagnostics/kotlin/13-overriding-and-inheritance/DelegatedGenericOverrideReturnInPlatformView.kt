//! tests: K13007 near-miss
//! tests: K13008 near-miss
//! no-stdlib-modules: commonMain
//! verdict: kotlinc 2.4.20 reject h=9f4161b28364909b RETURN_TYPE_MISMATCH_ON_OVERRIDE@19:36
// ===== file: Page.kt =====
// MODULE: commonMain
interface Page<T> : List<T>
class PageImpl<T>(items: List<T>) : Page<T>, List<T> by items
interface Retriever {
    suspend fun items(): List<CharSequence>
    val page: List<String?>
    fun wrong(): List<Int>
}
// ===== file: RetrieverImpl.kt =====
// MODULE: jvmMain -> refines:commonMain
abstract class RetrieverImpl : Retriever {
    abstract override suspend fun items(): PageImpl<String>
    abstract override val page: PageImpl<String>
    abstract override fun wrong(): PageImpl<String> //~ K13007 return-type
}
