//! expect: none
//! verdict: kotlinc 2.4.20 accept h=01a5348b1c13ac45
// ===== file: JavaOverloads.java =====
import java.util.concurrent.Callable;
import java.util.function.Consumer;

public class JavaOverloads {
    public static class Token { public Token getNext() { return null; } }
    public static class Root { public Token getFirstToken() { return null; } }

    public interface Ops<K, V> {
        interface Spec<K, V> { void always(); }
    }
    public interface Message<T> { T getPayload(); }
    public interface MessageSelector { boolean accept(Message<?> message); }

    public interface Udf0<R> { R call(); }
    public interface Udf1<T, R> { R call(T v); }

    public static class DoubleAssert { public DoubleAssert isCloseTo(double expected, double offset) { return this; } }
    public static class StringAssert { public StringAssert isNotEmpty() { return this; } }
    public static class CompAssert<T extends Comparable<? super T>> {
        public CompAssert<T> isLessThan(T other) { return this; }
        public CompAssert<T> isGreaterThan(T other) { return this; }
    }
    public static class BoolAssert { public BoolAssert isTrue() { return this; } }
    public static class LongAssert { public LongAssert isPositive() { return this; } }
    public static class Assertions {
        public static <T extends Comparable<? super T>> CompAssert<T> assertThat(T actual) { return new CompAssert<>(); }
        public static DoubleAssert assertThat(double actual) { return new DoubleAssert(); }
        public static DoubleAssert assertThat(Double actual) { return new DoubleAssert(); }
        public static StringAssert assertThat(CharSequence actual) { return new StringAssert(); }
        public static StringAssert assertThat(String actual) { return new StringAssert(); }
        public static BoolAssert assertThat(boolean actual) { return new BoolAssert(); }
        public static BoolAssert assertThat(Boolean actual) { return new BoolAssert(); }
        public static LongAssert assertThat(long actual) { return new LongAssert(); }
        public static LongAssert assertThat(Long actual) { return new LongAssert(); }
    }
}
// ===== file: Use.kt =====
import java.util.concurrent.Callable
import java.util.function.Consumer
import kotlin.reflect.KFunction
import kotlin.reflect.KFunction0
import kotlin.reflect.KFunction1
import kotlin.reflect.KProperty0

// #2821 & #3267
interface KotestMatcher<T>
infix fun <T, U : T> T.should(matcher: KotestMatcher<U>?) {}
infix fun <T> T.should(matcher: (T) -> Unit) {}
fun <T> containExactlyInAnyOrder(vararg expected: T): KotestMatcher<Collection<T>> =
    object : KotestMatcher<Collection<T>> {}
fun checkKotestShould(value: String, matcher: KotestMatcher<String>, keys: Set<String>) {
    value should matcher
    keys should containExactlyInAnyOrder("a", "b")
}

// #2829
fun checkGenerateSequence(root: JavaOverloads.Root) =
    generateSequence(root.firstToken) { it.next }.toList()

// #2893
suspend fun <K : Any, V : Any> JavaOverloads.Ops<K, V>.deleteAndAwait(vararg key: K): Long = 1
suspend fun <K : Any, V : Any> JavaOverloads.Ops<K, V>.deleteAndAwait(
    key: K,
    callback: Consumer<JavaOverloads.Ops.Spec<K, V>>,
): Boolean = true
fun <T> runSuspend(block: suspend () -> T): T = TODO()
fun checkDeleteAndAwait(ops: JavaOverloads.Ops<String, String>) {
    runSuspend { JavaOverloads.Assertions.assertThat(ops.deleteAndAwait("foo", { it.always() }))!!.isTrue() }
}

// #2908
class FilterConfig { fun requireTrue(value: Boolean) {} }
class FilterDsl {
    inline fun <reified P : Any> filter(
        crossinline predicate: (P) -> Boolean,
        crossinline config: FilterConfig.() -> Unit,
    ) {}
    fun filter(selector: JavaOverloads.MessageSelector, config: FilterConfig.() -> Unit = {}) {}
}
fun checkExplicitGenericFilter(d: FilterDsl) =
    d.filter<JavaOverloads.Message<*>>({ message -> message.payload != null }) { requireTrue(true) }

// #2928
class TreeNode(val children: List<TreeNode>)
private fun List<TreeNode>.leaves(): List<TreeNode> = flatMap { it.children.leaves() }

// #3042
interface NamedUdf<R, Self>
class Named0<R> : NamedUdf<R, Named0<R>>
class Named1<T, R> : NamedUdf<R, Named1<T, R>>
class UdfReg
inline fun <R, reified U : NamedUdf<R, *>> UdfReg.register(value: U): U = value
fun interface KtUdf0<R> : JavaOverloads.Udf0<R> { override fun call(): R }
fun interface KtUdf1<T, R> : JavaOverloads.Udf1<T, R> { override fun call(v: T): R }
inline fun <reified R> udf(name: String, nondet: Boolean, func: KtUdf0<R>): Named0<R> = Named0()
inline fun <reified T, reified R> udf(name: String, nondet: Boolean, func: KtUdf1<T, R>): Named1<T, R> = Named1()
@JvmName("prop0")
inline fun <reified R> udf(name: String, func: KProperty0<() -> R>, nondet: Boolean = false): Named0<R> =
    udf(name, nondet, func.get())
@JvmName("prop1")
inline fun <reified T, reified R> udf(name: String, func: KProperty0<(T) -> R>, nondet: Boolean = false): Named1<T, R> =
    udf(name, nondet, func.get())
inline fun <reified R> udf(name: String, func: KFunction0<R>, nondet: Boolean = false): Named0<R> =
    udf(name, nondet, func)
inline fun <reified T, reified R> udf(name: String, func: KFunction1<T, R>, nondet: Boolean = false): Named1<T, R> =
    udf(name, nondet, func)
@JvmName("reg0")
inline fun <reified R> UdfReg.register(func: KProperty0<() -> R>, nondet: Boolean = false): Named0<R> =
    register(udf(func.name, func, nondet))
@JvmName("reg1")
inline fun <reified T, reified R> UdfReg.register(func: KProperty0<(T) -> R>, nondet: Boolean = false): Named1<T, R> =
    register(udf(func.name, func, nondet))

// #3194
class ManyParsers
interface ParserExt {
    infix fun Char.or(that: Char): ManyParsers = ManyParsers()
    infix fun CharRange.or(that: CharRange): ManyParsers = ManyParsers()
    infix fun ManyParsers.or(that: CharRange): ManyParsers = this
}
object CsvParser : ParserExt {
    val text = '\u0020'..'\u0021' or '\u0023'..'\u002b' or '\u002d'..'\u007e'
}

// #3243
fun <T> stateList(): MutableList<T> = mutableListOf()
fun <T> stateList(vararg elements: T): MutableList<T> = elements.toMutableList()
val emptyStateList: MutableList<String> = stateList()

// #3309
fun checkContentEquals(
    a: Array<String>,
    b: Array<String>,
    m: Map<String, Array<String>>,
    n: Map<String, Array<String>>,
): Boolean {
    if (!a.contentEquals(b)) return false
    m.keys.forEach { key -> if (!m[key].contentEquals(n[key])) return false }
    return true
}

// #3315
interface ActionScope {
    fun <T> propagate(c: Callable<T>): Callable<T>
    fun <T> propagate(f: KFunction<T>): KFunction<T>
    fun <T> propagate(f: () -> T): () -> T
}
fun <T> checkPropagate(scope: ActionScope, c: Callable<T>, kf: KFunction<T>, fn: () -> T) {
    scope.propagate(c)
    scope.propagate(kf)
    scope.propagate(fn)
}

// #3321
fun <A : Comparable<A>> checkAssertJ(a: A, b: A, d: Double, map: Map<String, String>) {
    JavaOverloads.Assertions.assertThat(a)!!.isLessThan(b)
    JavaOverloads.Assertions.assertThat(a)!!.isGreaterThan(b)
    JavaOverloads.Assertions.assertThat(d)!!.isCloseTo(0.5, 0.35)
    JavaOverloads.Assertions.assertThat(map["k"])!!.isNotEmpty()
}
