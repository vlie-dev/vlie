//! expect: none
//! verdict: kotlinc 2.4.20 accept h=6c655d3a31a29b66
// Reproduction for #3122: Arrow `either` Raise receiver, `ensure`, member
// extension `bind`, and Ktor `suspend inline fun HttpClient.get(urlString, block)`.
// ===== file: ArrowAndKtorStubs.kt =====
package probe.arrow

sealed class Either<out A, out B>
interface Raise<in Error> {
    fun raise(r: Error): Nothing
    fun <A> Either<Error, A>.bind(): A
}
inline fun <Error, A> either(block: Raise<Error>.() -> A): Either<Error, A> = TODO()
inline fun <Error> Raise<Error>.ensure(condition: Boolean, raise: () -> Error) {}

class HttpStatusCode { fun isSuccess(): Boolean = true }
class HttpRequestBuilder
fun HttpRequestBuilder.bearerAuth(token: String) {}
class HttpResponse(val status: HttpStatusCode = HttpStatusCode()) {
    suspend fun bodyAsText(): String = ""
}
suspend inline fun <reified T> HttpResponse.body(): T = TODO()
class HttpClient : AutoCloseable { override fun close() {} }
suspend inline fun HttpClient.get(
    urlString: String,
    block: HttpRequestBuilder.() -> Unit = {},
): HttpResponse = HttpResponse()
// ===== file: Use.kt =====
package probe.use

import probe.arrow.*

fun buildClient() = HttpClient()
fun one(url: String): Either<String, List<String>> = TODO()

suspend fun fetch(url: String, t: String?, c: HttpClient): Either<String, List<String>> =
    either {
        val response =
            c.get(urlString = url) {
                if (t != null) { bearerAuth(t) }
            }
        ensure(response.status.isSuccess()) { "bad ${response.bodyAsText()}" }
        response.body()
    }

private fun List<String>.versions(t: String?): Either<String, List<Int>> =
    either {
        this@versions.map { s ->
            val p: suspend () -> HttpResponse = {
                buildClient().use { http -> http.get(urlString = s) { if (t != null) bearerAuth(t) } }
            }
            p.hashCode()
        }
    }

fun bindInsideFlatMap(): Either<String, List<String>> =
    either {
        listOf("a").flatMap { url -> one(url).bind() }
    }
