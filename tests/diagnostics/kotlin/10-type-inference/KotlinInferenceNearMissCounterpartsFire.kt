//! verdict: kotlinc 2.4.20 reject h=411c337f6472646e NO_VALUE_FOR_PARAMETER@20:7 RETURN_TYPE_MISMATCH@25:45 ARGUMENT_TYPE_MISMATCH@35:18 TYPE_MISMATCH@43:51 ARGUMENT_TYPE_MISMATCH@49:21 CANNOT_INFER_PARAMETER_TYPE@55:14 INITIALIZER_TYPE_MISMATCH@62:19 INITIALIZER_TYPE_MISMATCH@68:34 NONE_APPLICABLE@76:5 UNRESOLVED_REFERENCE_WRONG_RECEIVER@82:9 INAPPLICABLE_CANDIDATE@92:22 INAPPLICABLE_CANDIDATE@93:25 DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH@101:32 INITIALIZER_TYPE_MISMATCH@108:39 UNSAFE_CALL@116:18 UNRESOLVED_REFERENCE_WRONG_RECEIVER@122:7 ARGUMENT_TYPE_MISMATCH@130:20 INAPPLICABLE_CANDIDATE@131:28 NAMED_PARAMETER_NOT_FOUND@137:17 INITIALIZER_TYPE_MISMATCH@143:23
// Rejected near-miss counterparts for Kotlin inference, overload, callable
// reference, delegate, and receiver issues: #2790, #2804, #2821, #2881, #2892,
// #2908, #2919, #2925, #2928, #2930, #2942, #2956, #2972, #3084, #3090, #3093,
// #3118, #3183, #3188, #3190, #3192, #3194, #3195, #3197, #3199, #3205, #3206,
// #3207, #3264, #3267.

import java.util.function.Function
import kotlin.reflect.KProperty
import kotlin.reflect.KProperty1

// #2790: inherited default argument still rejects missing required arg
interface BaseDefault {
    fun fmt(a: Int, b: String = "x"): String
}
class SubDefault : BaseDefault {
    override fun fmt(a: Int, b: String): String = "$a$b"
}
fun inheritedDefaultMissingArgFires(s: SubDefault) {
    s.fmt() //~ K11002
}

// #2804, #2930, #3183: mapNotNull returns List<String>, incompatible with List<Int>
fun nullableLambdaResultAssignedToNonNullListFires(xs: List<Int>): List<Int> {
    val mapped: List<Int> = xs.mapNotNull { if (it > 0) "ok" else null } //~ K08001
    return mapped
}

// #2821, #3267, #2956: matcher overload rejects incompatible argument type
interface Matcher<in T> {
    fun matches(x: T): Boolean
}
fun <T> checkThat(actual: T, matcher: Matcher<T>) {}
fun matcherWrongTypeFires(m: Matcher<String>) {
    checkThat(1, m) //~ K10004
}

// #2881: interface delegation rejects mismatched delegated type
interface Service {
    fun run(): Int
}
class OtherService
class BadDelegation(o: OtherService) : Service by o //~ K08001

// #2892: stream-like overload rejects conflicting element types
class StreamBox<T>
fun <T> mergeStreams(a: StreamBox<T>, b: StreamBox<T>): StreamBox<T> = a
fun conflictingStreamTypeFires(a: StreamBox<Int>, b: StreamBox<String>) {
    mergeStreams(a, b) //~ K10004
}

// #2908: unconstrained generic call without expected type reports K10003
fun <T> emptyCarrier(): List<T> = emptyList()
fun uninferrableCarrierFires() {
    val xs = emptyCarrier() //~ K10003
    xs.hashCode()
}

// #2919, #3264: nullable return type cannot satisfy non-null target
fun nullableString(): String? = null
fun nullableReturnNearMissFires(): String {
    val s: String = nullableString() //~ K12001
    return s
}

// #2925: incompatible SAM constructor type arguments
fun samConstructorMismatchFires() {
    val f: Function<Int, String> = Function<String, String> { it } //~ K08001
    f.apply(1)
}

// #2928, #3194: overload set rejects wrong argument type
fun pickOverload(x: Int): Int = x
fun pickOverload(x: String): String = x
fun overloadWrongArgFires() {
    pickOverload(true) //~ K11003
}

// #2942: extension function rejects inapplicable receiver
fun String.onlyStrings(): Int = length
fun wrongReceiverExtensionFires() {
    123.onlyStrings() //~ K06011
}

// #2972, #3190, #3197: unbound vs bound callable reference mismatch
class Item(val name: String) {
    fun addItem(x: Int): Int = x
}
fun takesIntFn(f: (Int) -> Int): Int = f(1)
fun takesStringFn(f: (String) -> Int): Int = f("a")
fun callableRefNearMissesFire(item: Item) {
    takesIntFn(Item::addItem) //~ K11003
    takesStringFn(item::addItem) //~ K11003
}

// #3084, #3093, #3207: delegate property type mismatch
class StrDelegate {
    operator fun getValue(thisRef: Any?, prop: KProperty<*>): String = "s"
}
class BadDelegates {
    val wrongDelegateType: Int by StrDelegate() //~ K16017
}

// #3090: nested factory rejects mismatched target type
class Wrapper<T>(val v: T)
fun <T> wrap(v: T): Wrapper<T> = Wrapper(v)
fun nestedFactoryMismatchFires() {
    val bad: Wrapper<Wrapper<String>> = wrap(wrap(1)) //~ K08001
    bad.hashCode()
}

// #3118: calling bounded non-null extension inside `apply` on nullable receiver without `?.` fails
open class Base3118
fun <T : Base3118> T.handle3118(): Int = 1
fun <T : Base3118> T?.unsafeApplyFires() {
    this.apply { handle3118() } //~ K10005
}

// #3188, #3192: bounded generic extension rejects receiver outside bound
fun <T : CharSequence> T.charLen(): Int = length
fun boundedReceiverNearMissFires(n: Int) {
    n.charLen() //~ K06011
}

// #3195, #3206: vararg forwarding rejects wrong element / property ref type
fun acceptStrings(vararg xs: String): Int = xs.size
fun acceptProps(vararg ps: KProperty1<Item, String>): Int = ps.size
class OtherItem(val count: Int)
fun varargNearMissesFire(xs: Array<Int>) {
    acceptStrings(*xs) //~ K11003
    acceptProps(OtherItem::count) //~ K11003
}

// #3199: named/default overload rejects unknown named parameter
fun namedTarget(a: Int = 1, b: String = "x"): Int = a + b.length
fun unknownNamedParamFires() {
    namedTarget(unknown = 2) //~ K11004
}

// #3205: generic function property return type rejects wrong target
class GenericFnHolder<T>(val fn: (T) -> Int)
fun genericFnPropertyMismatchFires(h: GenericFnHolder<String>) {
    val wrong: String = h.fn("ok") //~ K08001
    wrong.length
}
