//! tests: K10003 callable-reference-postponed-atoms-are
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=2c73ca0b4a7429e8
import kotlin.reflect.KCallable
import kotlin.reflect.KFunction
import kotlin.reflect.KFunction1
import kotlin.reflect.KMutableProperty
import kotlin.reflect.KMutableProperty0
import kotlin.reflect.KMutableProperty1
import kotlin.reflect.KProperty
import kotlin.reflect.KProperty0
import kotlin.reflect.KProperty1

interface Node
class Box(val value: Int, var mutableValue: Int = 0)
class GenericBox<T>(val value: T)
class Outer(val tag: String) {
    inner class Inner(val x: Int)
    class Nested(val x: Int)
}

fun withDefault(x: Int, y: Int = 0): String = "$x:$y"
fun withVararg(vararg xs: Int): String = xs.size.toString()
fun withPrefixAndVararg(prefix: String, vararg xs: Int): String = prefix
fun nonTrailingVararg(vararg xs: Int, suffix: String): String = suffix
fun optTrailingVararg(vararg xs: Int, suffix: String = ""): String = suffix
fun nonUnit(x: Int): String = "$x"
fun <T> genericId(x: T): T = x
fun String.extLen(): Int = length
fun makeStr(): String = "text"

fun <T> combine(consume: (T) -> Int, produce: () -> T): Int = consume(produce())
fun <T, R> pipe(f: (T) -> R, g: (R) -> Int, x: T): Int = g(f(x))

fun interface StrToInt {
    fun apply(s: String): Int
}

fun takeSam(f: StrToInt): Int = f.apply("hi")
fun takeJavaSam(f: java.util.function.Function<String, Int>): Int = f.apply("hi")
fun takeUnitFn(f: (Node) -> Unit) {}

private fun String.tr(block: Node.() -> Unit): Node = TODO()
private fun String.tr(f: KFunction1<Node, Sequence<Node>>) = f(TODO())
private fun Node.children(): Sequence<Node> = TODO()
private fun toSeq(n: Node): Sequence<Node> = TODO()

private fun defVsExact(f: (Int) -> String): Int = 1
private fun defVsExact(f: (Int, Int) -> String): String = ""

private fun <R> genDefVsExact(f: (Int) -> R): Int = 1
private fun <R> genDefVsExact(f: (Int, Int) -> R): String = ""

private fun kfnVsFn(f: (Node) -> Sequence<Node>): Int = 1
private fun kfnVsFn(f: KFunction1<Node, Sequence<Node>>): String = ""

fun test(
    list: List<String>,
    ints: List<Int>,
    boxes: List<GenericBox<String>>,
    files: List<java.io.File>,
    s: String,
    code: String,
    box: Box,
    outer: Outer,
): Int {
    fun <T> localId(x: T): T = x

    val lengths = list.map(String::length)
    val chars = ints.map(s::get)
    val defaulted = ints.map(::withDefault)
    val vararged = ints.map(::withVararg)
    ints.forEach(::nonUnit)
    takeUnitFn(::toSeq)
    val generic = ints.map(::genericId)
    val localGeneric = ints.map(::localId)
    val boxed = ints.map(::Box)
    val genericBoxed = ints.map(::GenericBox)
    val extLens = list.map(String::extLen)
    val boundExt: () -> Int = s::extLen
    val propValues = boxes.map(GenericBox<String>::value)
    val fileNames = files.map(java.io.File::getName)
    val parsedInts = list.map(Integer::parseInt)
    val zeroVararg: () -> String = ::withVararg
    val twoVararg: (Int, Int) -> String = ::withVararg
    val arrayVararg: (IntArray) -> String = ::withVararg
    val prefixOnly: (String) -> String = ::withPrefixAndVararg
    val prefixTwo: (String, Int, Int) -> String = ::withPrefixAndVararg
    val nonTrailRef: (IntArray, String) -> String = ::nonTrailingVararg
    val optTrailDirect: (IntArray, String) -> String = ::optTrailingVararg
    val optTrailOmit: (IntArray) -> String = ::optTrailingVararg
    val optTrailElem: (Int, Int) -> String = ::optTrailingVararg
    val innerUnbound: (Outer, Int) -> Outer.Inner = Outer::Inner
    val innerBound: (Int) -> Outer.Inner = outer::Inner
    val nestedCtor: (Int) -> Outer.Nested = Outer::Nested
    val kpropCov: KProperty1<Box, Any> = Box::mutableValue
    val kmutExact: KMutableProperty1<Box, Int> = Box::mutableValue
    val kmutOut: KMutableProperty1<Box, out Any> = Box::mutableValue
    val kprop0: KProperty0<Int> = box::value
    val kmut0: KMutableProperty0<Int> = box::mutableValue
    val baseCallable: KCallable<*> = Box::value
    val baseProp: KProperty<*> = Box::value
    val baseMutProp: KMutableProperty<*> = Box::mutableValue
    val baseFn: KFunction<*> = ::nonTrailingVararg
    val baseKtFn: kotlin.Function<*> = ::nonTrailingVararg
    val fromRef = combine({ it.length }, ::makeStr)
    val fromLambda = combine(String::length, { "text" })
    val piped = pipe(String::length, Int::inc, "hi")
    val sam = takeSam(String::length)
    val javaSam = takeJavaSam(String::length)
    val seq = code.tr(Node::children)
    val firstNode: Node = seq.first()
    val lastNode: Node = seq.last()
    val filteredNodes: Sequence<Node> = seq.filter { it.hashCode() > 0 }
    val directNode: Node = code.tr { }
    val exactWinner: String = defVsExact(::withDefault)
    val genExactWinner: String = genDefVsExact(::withDefault)
    val kfnWinner: String = kfnVsFn(::toSeq)
    val firstLen: Int = lengths.first()
    val firstChar: Char = chars.first()
    val firstDef: String = defaulted.first()
    val firstVar: String = vararged.first()
    val firstGen: Int = generic.first()
    val firstLocalGen: Int = localGeneric.first()
    val firstBox: Box = boxed.first()
    val firstGBox: GenericBox<Int> = genericBoxed.first()
    val firstExt: Int = extLens.first()
    val firstProp: String = propValues.first()
    val firstFile: String? = fileNames.first()
    val firstParsed: Int = parsedInts.first()
    return firstLen + firstChar.code + firstDef.length + firstVar.length +
        firstGen + firstLocalGen + firstBox.value + firstGBox.value + firstExt +
        boundExt() + firstProp.length + (firstFile?.length ?: 0) + firstParsed +
        zeroVararg().length + twoVararg(1, 2).length +
        arrayVararg(intArrayOf(1)).length + prefixOnly("a").length +
        prefixTwo("a", 1, 2).length + nonTrailRef(intArrayOf(1), "a").length +
        optTrailDirect(intArrayOf(1), "a").length + optTrailOmit(intArrayOf(1)).length +
        optTrailElem(1, 2).length + innerUnbound(outer, 1).x + innerBound(1).x +
        nestedCtor(1).x + kpropCov.hashCode() + kmutExact.hashCode() +
        kmutOut.hashCode() + kprop0.hashCode() + kmut0.hashCode() +
        baseCallable.hashCode() + baseProp.hashCode() + baseMutProp.hashCode() +
        baseFn.hashCode() + baseKtFn.hashCode() + fromRef + fromLambda + piped +
        sam + javaSam + firstNode.hashCode() + lastNode.hashCode() +
        filteredNodes.hashCode() + directNode.hashCode() + exactWinner.length +
        genExactWinner.length + kfnWinner.length
}
