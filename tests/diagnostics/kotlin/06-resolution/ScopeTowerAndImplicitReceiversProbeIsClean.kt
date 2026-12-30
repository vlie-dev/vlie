//! verdict: kotlinc 2.5.0 accept h=0885f9e7610ca466 RETURN_VALUE_NOT_USED@82:28
// ===== file: JavaProjectApi.java =====
public class JavaProjectApi {
    public interface Action<T> { void execute(T t); }
    public interface Closure<V> {}
    public interface Task { void dependsOn(String path); }
    public interface ExtContainer {
        <T> void configure(Class<T> type, Action<? super T> action);
    }
    public interface Project {
        ExtContainer getExtensions();
        Object configure(Object target, Closure<?> closure);
        Task task(String name, Closure<?> closure);
    }
}
// ===== file: ExtPkg.kt =====
package extpkg

import JavaProjectApi

inline fun <reified T : Any> JavaProjectApi.ExtContainer.configure(noinline action: T.() -> Unit) {}

class Flow<T>
fun <T, R> Flow<T>.transform(a: Int, block: (T) -> R): Flow<R> = Flow()

class FunctionBuilder { fun function(block: () -> Unit) {} }
fun function(block: FunctionBuilder.() -> Unit) {}
class JsonObjBuilder { fun put(k: String, v: String) {} }
class ToolBuilder {
    fun function(name: String, description: String? = null, parameters: String) {}
    fun function(name: String, description: String? = null, parameters: JsonObjBuilder.() -> Unit) {}
}
class RequestBuilder {
    var tools: List<String>? = null
    fun tools(block: ToolBuilder.() -> Unit) {}
}
fun request(block: RequestBuilder.() -> Unit) = RequestBuilder().apply(block)

class Serializer<T>
open class Json {
    fun <T> encodeToString(serializer: Serializer<T>, value: T): String = ""
    fun <T> encodeToJsonElement(serializer: Serializer<T>, value: T): Int = 0
    fun <T> decodeFromJsonElement(deserializer: Serializer<T>, element: Int): T = TODO()
    companion object Default : Json()
}
inline fun <reified T> Json.encodeToString(value: T): String = ""
inline fun <reified T> Json.encodeToJsonElement(value: T): Int = 0
inline fun <reified T> Json.decodeFromJsonElement(element: Int): T = TODO()

// #2866
interface Described { val description: String }
interface Predicate<in T> : (T) -> Boolean, Described
fun <T> allPred(items: List<Predicate<T>>): Predicate<T> = TODO()
fun <T> allPred(vararg items: Predicate<T>): Predicate<T> = allPred(items.asList())

// #3263
fun <A : Any> Result<A>.returnOrThrow(onFailure: List<(Throwable) -> Unit>): A = getOrThrow()
// ===== file: Use.kt =====
package usepkg

import JavaProjectApi
import extpkg.*

// #2856
class ProbeCfg { var flag: Boolean = false }
fun JavaProjectApi.Project.probeConfigure() {
    val typed: JavaProjectApi.ExtContainer = extensions //~ K46001
    typed.configure<ProbeCfg> { flag = true }
}

// #2865
interface NullableComparator { fun matches(value: String?): Boolean }
fun nullableComparator(expected: String?): NullableComparator = object : NullableComparator {
    override fun matches(value: String?): Boolean = value.equals(expected, ignoreCase = true)
}

// #2866
class PredTest {
    fun allPred() {
        val matched = allPred<Int>()(1)
        val label = allPred<Int>().description
        matched.toString() + label
    }
}

// #2870
class FlowDsl {
    fun <T> transform(block: (T) -> String) {}
}
fun dslFlow(block: FlowDsl.() -> Unit) = FlowDsl().apply(block)
fun probeDsl() {
    dslFlow { transform<String> { "result" } }
    request { tools { function(name = "tool", parameters = "{}") } }
    request { tools { function(name = "tool", description = "d") { put("x", "y") } } }
}

// #2895
fun roundTripJson() {
    Json.encodeToString(1)
    val value = Json.encodeToJsonElement(1)
    Json.decodeFromJsonElement<Int>(value)
}

// #2917
class Prop<T> { fun set(v: T) {} }
abstract class ExampleTask : JavaProjectApi.Task { abstract val title: Prop<String> }
internal inline fun <reified T : JavaProjectApi.Task> JavaProjectApi.Project.task(
    name: String,
    noinline configuration: T.() -> Unit,
) {}
fun JavaProjectApi.Project.testTask() = task<ExampleTask>("sample") {
    title.set("sample")
    dependsOn("other")
}

// #2926
fun minFullyQualified(a: Int, b: Int): Int = kotlin.math.min(a, b)

// #2975
class Strategy { fun select() {} }
class StrategyConsumer {
    var resolutionStrategy: JavaProjectApi.Closure<Any>? = null
    fun resolutionStrategy(action: JavaProjectApi.Action<in Strategy>? = null) {}
    fun run() { resolutionStrategy { strategy -> strategy.select() } } //~ K46001
}

// #3044
interface KernelHost {
    fun declare(v: String)
    fun execute(code: String)
}
interface NotebookBuilder {
    fun dependencies(vararg deps: String)
    fun import(vararg imps: String)
    fun onLoaded(body: KernelHost.() -> Unit)
    fun beforeCellExecution(body: KernelHost.() -> Unit)
    fun <T : Any> render(body: (T) -> Any)
}
abstract class NotebookIntegration {
    abstract fun NotebookBuilder.onLoaded()
}
open class SparkNotebook : NotebookIntegration() {
    open fun KernelHost.onLoaded() = Unit
    open fun KernelHost.beforeCellExecution() = Unit
    val dependencies = arrayOf("example:library:1")
    val imports = arrayOf("example.*")
    override fun NotebookBuilder.onLoaded() {
        dependencies(*dependencies)
        import(*imports)
        onLoaded { declare("x"); execute("x"); onLoaded() }
        beforeCellExecution { execute("x"); beforeCellExecution() }
        render<String> { it }
    }
}

// #3117
class W
fun workflow(vararg named: Unit, name: String, block: StringBuilder.() -> Unit) {}
fun checkWorkflowVar() {
    var workflow: W? = null
    workflow(name = "a") { append("x"); workflow = W() }
}

// #3121
class MockScope { fun respond(content: String): String = content }
class MockEngine private constructor(val handler: MockScope.(Int) -> String) {
    companion object {
        operator fun invoke(handler: MockScope.(Int) -> String): MockEngine = MockEngine(handler)
    }
}
fun checkMockEngine(response: String) = MockEngine { respond(content = response) }

// #3263
class Loader(private val hooks: List<(Throwable) -> Unit>) {
    fun <A : Any> Result<A>.returnOrThrow(): A = returnOrThrow(hooks)
}
