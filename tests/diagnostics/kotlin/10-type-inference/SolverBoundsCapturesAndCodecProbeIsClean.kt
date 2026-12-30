//! verdict: kotlinc 2.5.0 accept h=eb89758fb55c92dc ERROR_SUPPRESSION@19:16 RETURN_VALUE_NOT_USED@79:7 UNCHECKED_CAST@103:28
// ===== file: JavaRawAndCodec.java =====
import java.lang.reflect.Type;
import java.util.List;

public class JavaRawAndCodec {
    public interface Selection<T> {}
    public static class SelSet {
        @SuppressWarnings("rawtypes")
        public List<Selection> getSelections() { return null; }
    }
    public interface Codec<T> {}
    public interface Registry {
        <T> Codec<T> get(Class<T> type);
        <T> Codec<T> get(Class<T> type, List<Type> arguments);
    }
}
// ===== file: Use.kt =====
@file:Suppress("INVISIBLE_REFERENCE", "INVISIBLE_MEMBER")

import java.lang.reflect.Type
import kotlin.internal.OnlyInputTypes
import kotlin.reflect.KCallable
import kotlin.reflect.KClass
import kotlin.reflect.KClassifier
import kotlin.reflect.KFunction
import kotlin.reflect.KFunction1
import kotlin.reflect.KParameter
import kotlin.reflect.KProperty
import kotlin.reflect.KProperty1

// #2864
interface ComparatorLike<N> { fun compare(actual: N): Int }
fun <N : Comparable<N>> makeComparator(expected: N): ComparatorLike<N> =
    object : ComparatorLike<N> {
        override fun compare(actual: N): Int = actual.compareTo(expected)
    }

// #2884
var KCallable<*>.accessibleFlag: Boolean
    get() = true
    set(_) {}

class Mapper(val kClass: KClass<*>) {
    private val constructor = findConstructor(kClass)
    fun map() {
        constructor.accessibleFlag = true
    }
}
private fun <C : Any> findConstructor(kClass: KClass<C>): KFunction<C> = TODO()

// #2956
interface Matcher<in T> : (T) -> Boolean {
    operator fun not(): Matcher<T> = Negation(this)
    class Negation<in T>(private val negated: Matcher<T>) : Matcher<T> {
        override fun invoke(actual: T) = !negated.invoke(actual)
    }
    companion object {
        operator fun <T> invoke(fn: KFunction1<T, Boolean>): Matcher<T> = object : Matcher<T> {
            override fun invoke(actual: T) = fn(actual)
        }
    }
}
val isEmptyMatcher = Matcher(Collection<Any>::isEmpty)
fun <T> assertMatcher(actual: T, criteria: Matcher<T>) {}
fun assertMatcher(actual: String, criteria: Int) {}
fun checkNegatedMatcher() {
    assertMatcher(emptyList<Int>(), isEmptyMatcher)
    assertMatcher(listOf(1, 2, 3), !isEmptyMatcher)
}

// #3096
fun checkRawFlatMap(x: Map<String, List<JavaRawAndCodec.SelSet>>, base: JavaRawAndCodec.SelSet) {
    val y: MutableMap<String, MutableList<JavaRawAndCodec.Selection<*>>> = x
        .mapValues { (_, v) ->
            val s = base.selections.toMutableList() //~ K46001
            v.flatMapTo(s) { it.selections }
        }.toMutableMap()
    y.size
}

// #3327 & #3328
fun checkArrayCodec(
    registry: JavaRawAndCodec.Registry,
    type: Class<Any>,
    types: List<Type>,
): JavaRawAndCodec.Codec<Any?> =
    if (types.isEmpty()) registry.get(type) else registry.get(type, types) //~ K46001

private fun JavaRawAndCodec.Registry.getCodec(
    p: KParameter,
    type: Class<Any>,
    types: List<Type>,
): JavaRawAndCodec.Codec<Any> = get(type, types) //~ K46001

fun checkDataCodec(
    registry: JavaRawAndCodec.Registry,
    p: KParameter,
    types: Map<KClassifier, Type>,
): JavaRawAndCodec.Codec<Any> =
    registry.getCodec(
        p,
        (p.type.classifier as KClass<Any>).javaObjectType,
        p.type.arguments.mapNotNull { types[it.type?.classifier] }.toList(),
    )

// #3329
class Path<T, R>(val property: KProperty1<*, R?>)
interface Custom<T, R> : KProperty1<T, R> { val previous: Path<*, T> }
fun KProperty<*>.origin() = if (this is Custom<*, *>) this.previous.property else this

// #3330
object Forward {
    @JvmSynthetic
    @JvmName("inIterableExt")
    fun <@OnlyInputTypes T> KProperty<Iterable<T>?>.`in`(values: Iterable<T?>): String = ""

    @JvmSynthetic
    @JvmName("inExt")
    fun <@OnlyInputTypes T> KProperty<T?>.`in`(values: Iterable<T?>): String = ""

    fun <@OnlyInputTypes T> `in`(property: KProperty<T?>, values: Iterable<T?>): String =
        property.`in`(values)
}

// #3331
interface Page<out Token, out Item>
interface PageAction<Token, Item, Rsp : Page<Token, Item>, Self : PageAction<Token, Item, Rsp, Self>>
fun <Token, Item, Action : PageAction<Token, Item, Rsp, Action>, Rsp : Page<Token, Item>> page(
    action: Action,
): Action = action
