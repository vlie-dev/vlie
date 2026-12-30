//! verdict: kotlinc 2.5.0 accept h=6320db8dfb8e05e5 RETURN_VALUE_NOT_USED_COERCION@64:30
// ===== file: JavaFactoryAndExtract.java =====
import java.util.List;
import java.util.Map;
import java.util.function.Function;

public class JavaFactoryAndExtract {
    // #2875
    public interface ThrowingFn<T, R> extends Function<T, R> {
        static <T, R> ThrowingFn<T, R> of(Function<T, R> fn) { return null; }
    }
    public static class ListAssert<E> {
        public ListAssert<E> containsExactly(E... values) { return this; }
    }
    public static class IterableAssert<E> {
        public <V, C extends Iterable<V>> ListAssert<V> flatExtracting(Function<? super E, C> extractor) {
            return new ListAssert<>();
        }
    }
    public static class ObjectAssert<T> {
        public <V> ObjectAssert<V> extracting(Function<? super T, V> extractor) { return new ObjectAssert<>(); }
        public ListAssert<Object> extracting(Function<? super T, ?>... extractors) { return new ListAssert<>(); }
        public ObjectAssert<T> isEqualTo(Object expected) { return this; }
    }
    public static <E> IterableAssert<E> assertIterable(Iterable<E> actual) { return new IterableAssert<>(); }
    public static <T> ObjectAssert<T> assertObj(T actual) { return new ObjectAssert<>(); }

    // #2892
    public interface Entry<S, V> {
        static <S, K, V> MapEntry<S, K, V> of(Map<K, V> map) { return null; }
        static <S, V> ObjectEntry<S, V> of(V value) { return null; }
    }
    public interface MapEntry<S, K, V> extends Entry<S, V> {}
    public interface ObjectEntry<S, V> extends Entry<S, V> {}
    public static class Id {}
    public interface Stream<K, H, V> {
        long acknowledge(K key, String group, String... ids);
        long acknowledge(K key, String group, Id... ids);
        long acknowledge(String group, Entry<K, ?> entry);
    }

    // #2974
    public interface Action<T> { void execute(T t); }
    public interface Task { void setDescription(String d); }
    public interface TaskContainer {
        <T extends Task> void register(String name, Class<T> type, Action<? super T> action);
    }
}
// ===== file: Use.kt =====
// #2381 (kt47941)
sealed interface Metric
class Counter : Metric
class Gauge<T> : Metric
class Inv<L>(var x: L)
fun <K> fooProjected(y: List<K?>, x: Inv<in K?>, p: (Inv<K?>, K?) -> Unit) {}
fun <M> materialize(): M = TODO()
fun <T : Metric?> registerMetric(name: String, metric: T): T? {
    when (metric) {
        is Counter -> return metric
        is Gauge<*> -> {
            fooProjected(listOf(), Inv(metric)) { x, y ->
                var a = y
                a = materialize()
                a.hashCode() + x.hashCode()
            }
            return metric
        }
        else -> return null
    }
}

// #2875
fun checkExtracting() {
    val result = JavaFactoryAndExtract.assertIterable(listOf("ab", "cd"))!!.flatExtracting { it.toList() } //~ K46001
    result!!.containsExactly('a', 'b', 'c', 'd')
    JavaFactoryAndExtract.assertObj(" ")!!.extracting { it -> it.trim() }!!.isEqualTo("") //~ K46001
}

// #2892
suspend fun <K : Any, H : Any, V : Any> JavaFactoryAndExtract.Stream<K, H, V>.acknowledgeAndAwait(
    key: K,
    group: String,
    vararg ids: String,
) = acknowledge(key, group, *ids)
suspend fun <K : Any, H : Any, V : Any> JavaFactoryAndExtract.Stream<K, H, V>.acknowledgeAndAwait(
    key: K,
    group: String,
    vararg ids: JavaFactoryAndExtract.Id,
) = acknowledge(key, group, *ids)
suspend fun <K : Any, H : Any, V : Any> JavaFactoryAndExtract.Stream<K, H, V>.acknowledgeAndAwait(
    group: String,
    entry: JavaFactoryAndExtract.Entry<K, *>,
) = acknowledge(group, entry)
fun <T> runBlock(block: suspend () -> T): T = TODO()
fun verifyBlock(block: () -> Unit) = block()
fun checkNestedJavaFactory(stream: JavaFactoryAndExtract.Stream<String, String, String>) {
    runBlock { stream.acknowledgeAndAwait("foo", JavaFactoryAndExtract.Entry.of("bar")) }
    verifyBlock { stream.acknowledge("foo", JavaFactoryAndExtract.Entry.of("bar")) }
}

// #2903
class PluginConfig { lateinit var observer: (String) -> Unit }
class PluginBuilder<C : Any>(val pluginConfig: C) {
    fun onResponse(block: () -> Unit) {}
}
fun <C : Any> createClientPlugin(
    name: String,
    createConfiguration: () -> C,
    body: PluginBuilder<C>.() -> Unit,
) {}
val plugin = createClientPlugin("probe", ::PluginConfig) {
    val observer = pluginConfig.observer
    onResponse { observer("event") }
}

// #2942
data class Item(val key: String, val values: List<String>)
data class EntryData(val key: String, val location: String, val values: List<String>)
class Container(val items: List<Item>) {
    fun getLinks(resolve: (String, Set<String>) -> String?) = items
        .flatMap { item -> item.values.map { value -> item to value } }
        .mapNotNull { (item, value) ->
            resolve(item.key, setOf(value))?.let {
                EntryData(item.key, it, listOf(value))
            }
        }.groupingBy { Pair(it.key, it.location) }
        .reduce { _, acc, el -> acc.copy(values = acc.values + el.values) }
        .values.distinct()
}

// #2974
fun registerTask(tasks: JavaFactoryAndExtract.TaskContainer) {
    tasks.register("task", JavaFactoryAndExtract.Task::class.java) { task ->
        task.setDescription("test") //~ K46001
    }
}

// #3002
class Registry { fun method() {} }
fun nestedMapInit() = mapOf<String, Map<String, Registry.() -> Unit>>(
    "outer" to mapOf("inner" to { method() }),
)

// #3052
class Expect<T>(val subject: T) {
    fun <R> feature(name: String, extractor: T.() -> R, assertion: Expect<R>.() -> Unit): Expect<T> = this
    fun toEqual(expected: T): Expect<T> = this
}
fun <T> expect(subject: T): Expect<T> = Expect(subject)
fun <T : Any> Expect<T?>.notToEqualNull(): Expect<T> = Expect(subject!!)
data class FieldInfo(val name: String, val nullable: Boolean)
data class RootInfo(val fields: List<FieldInfo>?)
fun checkAtriumDsl(struct: RootInfo) {
    expect(struct).feature("fields", { fields }) {
        notToEqualNull().feature("size", { size }) { toEqual(1) }
    }
}

// #3087
fun ser(value: Any?): String? = when (value) {
    is List<*> -> { val a = value.mapNotNull { e -> ser(e) }; a.toString() }
    else -> null
}

// #3090
class Req { val query: String get() = "" }
class Batch(val requests: List<Req>) {
    constructor(vararg requests: Req) : this(requests.toList())
}
inline fun <reified T : Any> makeMock(block: T.() -> Unit): T = TODO()
fun <T> everyBlock(block: () -> T): String = ""
fun checkBatchConstructor() = Batch(requests = listOf(makeMock { everyBlock { query } }))
