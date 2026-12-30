//! verdict: kotlinc 2.5.0 accept h=9fcfedc1bcc58dae RETURN_VALUE_NOT_USED@51:58
// ===== file: JavaContextBuilder.java =====
import java.util.Map;
import java.util.function.Consumer;

public class JavaContextBuilder {
    public static class CtxBuilder {
        public CtxBuilder of(Map<Object, Object> map) { return this; }
    }
    public JavaContextBuilder graphQLContext(Map<?, ?> map) { return this; }
    public JavaContextBuilder graphQLContext(Consumer<CtxBuilder> consumer) { return this; }
    public String build() { return ""; }
}
// ===== file: Use.kt =====
fun plusAssignNull(data: MutableList<Any?>) {
    data += null
}

data class Node(val verdict: Int)
data class Edge(val origin: Node)

fun listPlusMappedList(head: Node, edges: List<Edge>): List<Node> {
    val all = listOf(head) + edges.map { it.origin }
    return all.filter { it.verdict == 1 }
}

open class Column {
    fun equalTo(other: Any): Boolean = false
}
class TypedColumn<T, R> : Column()
class Dataset<T>
class Seq<T>(val items: List<T>)
data class Tuple2<A, B>(val _1: A, val _2: B)
fun <A, B> t(a: A, b: B): Tuple2<A, B> = Tuple2(a, b)
fun <T> Array<out T>.asSeq(): Seq<T> = Seq(toList())
fun <T> Dataset<T>.sort(vararg cols: Column): Dataset<T> = this
fun <T, R> Dataset<T>.select(col: TypedColumn<T, R>): Dataset<R> = Dataset()
inline operator fun <T, reified R> Dataset<T>.invoke(name: String): TypedColumn<T, R> = error("stub")
operator fun Dataset<*>.invoke(name: String): Column = error("stub")
operator fun <T, R> Dataset<T>.invoke(prop: kotlin.reflect.KProperty1<T, R>): TypedColumn<T, R> = error("stub")
infix fun <T> T.shouldBe(expected: T) {}

data class Row(val id: Int, val name: String)

fun compareDatasetColumns(dataset: Dataset<String>, rows: Dataset<Row>) {
    (dataset("a") == dataset("a")) shouldBe dataset("a").equalTo(dataset("a"))
    val pair: Tuple2<Int, String> = t(1, "a")
    val seq: Seq<Column> = arrayOf(dataset("a")).asSeq()
    val sorted: Dataset<Row> = rows.sort(rows(Row::id), rows(Row::name))
    val names: Dataset<String> = rows.select(rows(Row::name))
    pair.hashCode() + seq.hashCode() + sorted.hashCode() + names.hashCode()
}

fun consumerOverMap(b: JavaContextBuilder, ctx: Map<Any, Any>): String {
    val configured: JavaContextBuilder? = b.graphQLContext { x ->
        x.of(ctx) //~ K46001
    }
    return configured?.build() ?: ""
}

class MapDelegated(map: Map<String, Any?>) {
    val version: Int by map
    val label: String by map
}
