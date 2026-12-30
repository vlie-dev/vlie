//! verdict: kotlinc 2.4.20 accept h=dddb71111680e4fd
// ===== file: JavaPromiseAndCriteria.java =====
import java.util.Collection;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.CompletionStage;
import java.util.function.Consumer;

public class JavaPromiseAndCriteria {
    public interface Promise<T> {
        Promise<T> onSuccess(Consumer<? super T> handler);
    }
    public interface Expr<T> {}
    public interface Root {
        <T> Expr<T> traverse(String path);
    }
    public interface CriteriaBuilder {
        void addInClause(Expr<Object> expr, Collection<?> values);
        <T> void addInClauseTyped(Expr<T> expr, Collection<T> values);
    }
}
// ===== file: Use.kt =====
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CompletionStage
import java.util.function.Consumer
import kotlin.coroutines.resume
import kotlin.coroutines.suspendCoroutine
import kotlin.reflect.KProperty1

// #2989
class Ref<R>
internal inline fun <Ref2, T, V> JavaPromiseAndCriteria.Promise<T>.onUi(
    fn: JavaPromiseAndCriteria.Promise<T>.(Consumer<V>) -> JavaPromiseAndCriteria.Promise<T>,
    ref: Ref<Ref2>,
    crossinline action: (Ref2 & Any, V) -> Unit,
): JavaPromiseAndCriteria.Promise<T> = fn(Consumer { _ -> })
fun <R, T> JavaPromiseAndCriteria.Promise<T>.successOnUi(
    ref: Ref<R>,
    action: (R & Any, T) -> Unit,
): JavaPromiseAndCriteria.Promise<T> =
    onUi(JavaPromiseAndCriteria.Promise<T>::onSuccess, ref, action)

// #3190
class NodeItem
fun boundAddForEach(items: List<Any>, out: MutableList<NodeItem>) {
    items.also { _ -> items.map { if (it is NodeItem) it else NodeItem() }.forEach(out::add) }
}

// #3195
class Parser<out T> { fun <R> map(f: (T) -> R): Parser<R> = Parser() }
fun strP(s: String): Parser<String> = Parser()
fun <T> refP(f: () -> Parser<T>): Parser<T> = f()
fun <A, B> inOrderP(a: Parser<A>, b: Parser<B>): Parser<Pair<A, B>> = Parser()
fun <T> oneOfP(vararg p: Parser<T>): Parser<T> = p[0]
object ForwardParser {
    val field: Parser<String> = inOrderP(refP { parser }, strP(".foo")).map { it.first + it.second }
    val parser: Parser<String> = oneOfP(field, strP("a"))
}

// #3197
class Res<T> {
    fun <U> flatMap(f: (T) -> Res<U>): Res<U> = Res()
    fun <U> map(f: (T) -> U): Res<U> = Res()
}
class Weather(val message: String) { fun toConditions(): Res<Weather> = Res() }
fun getWeather(n: Int): Res<Weather> = Res()
fun unboundMemberRefChain(): Res<String> =
    getWeather(20).flatMap(Weather::toConditions).map { it.message }

// #3205 (including generic function typealias)
typealias RenderFn<D> = (D) -> String
abstract class Representable<D> {
    abstract val render: (D) -> String
    abstract val renderAlias: RenderFn<D>
}
class Factory<D> { fun unwrap(d: D): Any = d as Any }
class Impl<D>(val vf: Factory<D>) : Representable<D>() {
    override val render: (D) -> String = { vf.unwrap(it).toString() }
    override val renderAlias: RenderFn<D> = { vf.unwrap(it).toString() }
}

// #3206
interface Check<T>
class Person(val name: String, val email: String, val age: Int)
fun notBlank(): Check<String> = object : Check<String> {}
fun minVal(n: Int): Check<Int> = object : Check<Int> {}
infix fun <T, P> KProperty1<T, P>.validated(check: Check<P>): Check<T> = object : Check<T> {}
fun <T> allOf(vararg checks: Check<T>): Check<T> = checks[0]
val personValidator = allOf(
    Person::name validated notBlank(),
    Person::email validated notBlank(),
    Person::age validated minVal(18),
)

// #3317
suspend fun fetchSuspend(): String = suspendCoroutine { cont ->
    cont.resume("ok")
}

// #3318
fun addConstraint(block: (JavaPromiseAndCriteria.Root, JavaPromiseAndCriteria.CriteriaBuilder) -> Unit) {}
fun checkChainedTraverse(value: Any, typed: Collection<String>, path: String) {
    val collection = value as Collection<*>
    addConstraint { root, builder ->
        builder.addInClause(root.traverse(path), collection)
        builder.addInClauseTyped(root.traverse(path), typed)
    }
}

// #3335
class QueueBox<T>(val value: T)
class TimedQueue<T> {
    private fun handle(item: QueueBox<T>) {}
    fun runAll(collection: Collection<QueueBox<T>>) {
        collection.forEach { item -> handle(item) }
    }
}

// #3339
fun checkHashMapMap(map: MutableMap<String, String>): String =
    map.map { e -> e.key + "=" + e.value }.joinToString(separator = ":")

// #3341
interface RedisConn : AutoCloseable {
    fun async(): RedisAsync
}
interface RedisAsync {
    fun ping(): CompletionStage<String>
}
fun <C : AutoCloseable, R> CompletionStage<C>.thenComposeUsing(
    block: (C) -> CompletionStage<R>,
): CompletionStage<R> = TODO()
fun checkCompletionStage(conn: RedisConn): CompletionStage<String> =
    CompletableFuture.completedFuture(conn)!!.thenComposeUsing { it.async().ping() } //~ K46001
