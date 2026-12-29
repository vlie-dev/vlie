//! tests: K13007 near-miss
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=c5ab35758920d25e
interface Page<T> : List<T>
class PageImpl<T>(items: List<T>) : Page<T>, List<T> by items
interface Retriever { suspend fun items(): List<String> }
class RetrieverImpl : Retriever {
    override suspend fun items(): PageImpl<String> = TODO()
}
