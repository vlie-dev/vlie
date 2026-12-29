//! tests: K13007 near-miss
//! tests: K13008 near-miss
//! no-stdlib-modules: client
//! verdict: kotlinc 2.4.20 reject h=ddf6b0e40422d473 RETURN_TYPE_MISMATCH_ON_OVERRIDE@19:36
// ===== file: Page.kt =====
// MODULE: model
interface Page<T> : List<T>
class PageImpl<T>(items: List<T>) : Page<T>, List<T> by items
// ===== file: Retriever.kt =====
// MODULE: client -> model
interface Retriever {
    suspend fun items(): List<String>
    val page: List<String?>
    fun wrong(): List<Int>
}
abstract class RetrieverImpl : Retriever {
    abstract override suspend fun items(): PageImpl<String>
    abstract override val page: PageImpl<String>
    abstract override fun wrong(): PageImpl<String> //~ K13007 return-type
}
