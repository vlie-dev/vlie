//! expect: none
//! verdict: kotlinc 2.5.0 accept h=405478346e149bdd RETURN_VALUE_NOT_USED@84:7
// ===== file: JavaRetry.java =====
import java.time.Duration;
import java.util.function.Predicate;
import java.util.function.Supplier;

public class JavaRetry {
    public static class Config {
        public static <T> Builder<T> custom() { return new Builder<>(); }
        public static class Builder<T> {
            public Builder<T> waitDuration(Duration d) { return this; }
            public Builder<T> maxAttempts(int n) { return this; }
            public Builder<T> retryOnResult(Predicate<T> p) { return this; }
            public Config build() { return new Config(); }
        }
    }
    public static JavaRetry of(String name, Config config) {
        return new JavaRetry();
    }
    public static JavaRetry of(String name, Supplier<Config> supplier) {
        return new JavaRetry();
    }
}
// ===== file: Use.kt =====
import java.time.Duration

// #2380 (unitElvisWithRun)
interface PclaBox<F> {
    fun add(f: F)
}
fun <E> myPclaBuilder(x: PclaBox<E>.() -> Unit) {}
fun <T, R> T.myPclaRun(block: T.() -> R): R = TODO()
fun String.checkUnitElvisWithRun(result: String?) {
    myPclaBuilder {
        result ?: myPclaRun { Unit }
        add("a")
    }
}

// #2904 (concrete override of generic suspend method taking suspend function)
class TypeInfo
class HttpClient
class HttpRequestBuilder
class HttpResponse
interface Transport {
    suspend fun <T : Any> perform(info: TypeInfo, block: suspend (HttpClient) -> HttpResponse): T
    suspend fun <T : Any> perform(builder: HttpRequestBuilder, block: suspend (HttpResponse) -> T)
}
class ConcreteTransport : Transport {
    override suspend fun <T : Any> perform(
        info: TypeInfo,
        block: suspend (HttpClient) -> HttpResponse,
    ): T = TODO()
    override suspend fun <T : Any> perform(
        builder: HttpRequestBuilder,
        block: suspend (HttpResponse) -> T,
    ) {}
}
suspend fun <T> withIo(block: suspend () -> T): T = block()
fun wrapTransport(transport: ConcreteTransport): Transport = object : Transport by transport {
    override suspend fun <T : Any> perform(
        builder: HttpRequestBuilder,
        block: suspend (HttpResponse) -> T,
    ) {
        transport.perform(builder) { response -> withIo { block(response) } }
    }
}

// #2979 (overloaded DSL builder inside Java SAM lambda)
inline fun <T> RetryConfig(config: JavaRetry.Config.Builder<T>.() -> Unit): JavaRetry.Config =
    JavaRetry.Config.custom<T>()!!.apply(config).build()!!
@JvmName("UntypedRetryConfig")
inline fun RetryConfig(config: JavaRetry.Config.Builder<Any?>.() -> Unit): JavaRetry.Config =
    JavaRetry.Config.custom<Any?>()!!.apply(config).build()!!
fun checkRetryDsl() {
    val r = JavaRetry.of("testName") {
        RetryConfig {
            waitDuration(Duration.ofMillis(10))
            maxAttempts(6)
            retryOnResult { true }
        }
    }!!
    r.hashCode()
}

// #3053 (inherited default parameters + two-callback converter overload)
interface JsonBase {
    fun toJsonString(prettyPrint: Boolean = false, canonical: Boolean = false): String
}
class JsonObject : JsonBase {
    override fun toJsonString(prettyPrint: Boolean, canonical: Boolean): String = "{}"
}
class JsonValue(val obj: JsonObject?)
class KlaxonEngine
fun <T> KlaxonEngine.convert(
    k: kotlin.reflect.KClass<*>,
    fromJson: (JsonValue) -> T,
    toJson: (T) -> String,
    isUnion: Boolean = false,
): KlaxonEngine = this
val klaxonProbe = KlaxonEngine().convert(JsonObject::class, { it.obj!! }, { it.toJsonString() })

// #3199 (named argument + default value overload inside receiver lambda)
class AssertionAtom {
    fun pass() {}
    fun pass(description: String) {}
    fun pass(actual: Any?, description: String? = null) {}
}
class AssertionBuilder<T> {
    fun assert(d: String, e: Any?, f: AssertionAtom.(T) -> Unit): AssertionBuilder<T> = this
}
fun AssertionBuilder<String>.startsWithProbe(expected: String) =
    assert("starts", expected) { pass(actual = it.drop(1).take(expected.length)) }

// #2902 (bare fold extension on implicit List receiver)
class TextChunk(val text: String)
class TextAssembler {
    fun merge(chunk: TextChunk): TextAssembler = this
    fun build(): String = ""
}
fun List<TextChunk>.combineChunks(): String =
    fold(TextAssembler()) { assembler, chunk -> assembler.merge(chunk) }.build()

// #3050 (nested IntRange inside map)
data class RangeHolder(val a: IntArray, val b: Int)
fun checkNestedRange(): List<RangeHolder> =
    (1..15).map { RangeHolder(a = (it..15).toList().toIntArray(), b = it) }

// #3248 (multi-arg operator get with inferred return type)
class HeapField(val isNullReference: Boolean)
class HeapInstance {
    private fun readField(cls: String, name: String): HeapField? = HeapField(true)
    operator fun get(cls: String, name: String) = readField(cls, name)
}
fun checkIndexedGet(entry: HeapInstance): Boolean =
    entry["java.lang.ref.Reference", "referent"]!!.isNullReference

// #3045 (nested HTML builder loops with generic list chain)
interface HtmlTable {
    fun tr(block: HtmlTr.() -> Unit)
}
interface HtmlTr {
    fun th(block: HtmlCell.() -> Unit)
    fun td(block: HtmlCell.() -> Unit)
}
interface HtmlCell {
    operator fun String.unaryPlus()
}
class ScalaSeq<A>(private val items: List<A>) {
    fun toKotlin(): List<A> = items
}
fun <A> ScalaSeq<A>.asKotlinList(): List<A> = toKotlin()
interface Dataset<T> {
    fun getRows(limit: Int, truncate: Int): ScalaSeq<ScalaSeq<String>>
}
fun createHtmlTable(fillTable: HtmlTable.() -> Unit): String = ""
fun <T> Dataset<T>.renderHtml(limit: Int = 20): String = createHtmlTable {
    val tmpRows = getRows(limit, 30).asKotlinList().map { it.asKotlinList() }
    val rows = tmpRows.take(limit)
    tr { for (header in rows.first()) th { +header } }
    for (row in rows.drop(1)) tr { for (item in row) td { +item } }
}
