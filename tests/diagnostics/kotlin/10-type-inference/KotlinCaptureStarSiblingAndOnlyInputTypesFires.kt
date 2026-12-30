//! verdict: kotlinc 2.4.20 reject h=6bf10d8c0ea9d9f4 INITIALIZER_TYPE_MISMATCH@21:19 ARGUMENT_TYPE_MISMATCH@22:14 ARGUMENT_TYPE_MISMATCH@23:15 INITIALIZER_TYPE_MISMATCH@24:20 ARGUMENT_TYPE_MISMATCH@25:17 INITIALIZER_TYPE_MISMATCH@26:30 INITIALIZER_TYPE_MISMATCH@46:33 INITIALIZER_TYPE_MISMATCH@47:35 INITIALIZER_TYPE_MISMATCH@48:32 INITIALIZER_TYPE_MISMATCH@49:36 INITIALIZER_TYPE_MISMATCH@50:34 TYPE_INFERENCE_ONLY_INPUT_TYPES_ERROR@60:33 TYPE_INFERENCE_ONLY_INPUT_TYPES_ERROR@61:19 TYPE_INFERENCE_ONLY_INPUT_TYPES_ERROR@62:23 TYPE_INFERENCE_ONLY_INPUT_TYPES_ERROR@63:34 TYPE_INFERENCE_ONLY_INPUT_TYPES_ERROR@64:36
// Negative counterpart for #665 (Kotlin captured types), #3329 (star-projection
// sibling bounds), and #3330 (OnlyInputTypes via library metadata and smart-cast
// intersection inputs).

fun <T> first(l: MutableList<T>): T = l[0]
fun <T> addTo(l: MutableList<T>, v: T) {
    l.add(v)
}
fun <T> copyTo(a: MutableList<T>, b: MutableList<T>) {
    b.add(a[0])
}
fun <T> idList(l: MutableList<T>): MutableList<T> = l

fun kotlinCapturesReject(
    l: MutableList<*>,
    l2: MutableList<*>,
    nums: MutableList<out Number>,
    ints: MutableList<in Int>,
) {
    val s: String = first(l) //~ K08001
    addTo(l, "x") //~ K10004
    copyTo(l, l2) //~ K10004
    val s2: String = first(nums) //~ K08001
    addTo(ints, "x") //~ K10004
    val m: MutableList<Any?> = idList(l) //~ K08001
    s.length + s2.length + m.size
}

class Dep<K, out V : MutableList<K>>(val v: V)
fun <T : MutableList<*>> pull(d: Dep<*, T>): T = d.v

class DepBound<K : Number, out V : MutableList<K>>(val v: V)
fun <T : MutableList<*>> pullBound(d: DepBound<*, T>): T = d.v

class SelfBox<T : MutableList<T>>(val v: T)
fun <T : MutableList<T>> pullSelf(s: SelfBox<T>): T = s.v

fun starSiblingsReject(
    dStar: Dep<*, *>,
    dOut: Dep<out Number, *>,
    dIn: Dep<in Int, *>,
    db: DepBound<*, *>,
    sb: SelfBox<*>,
) {
    val aBad: MutableList<Any?> = pull(dStar) //~ K08001
    val bBad: MutableList<Number> = pull(dOut) //~ K08001
    val cBad: MutableList<Int> = pull(dIn) //~ K08001
    val dbBad: MutableList<Number> = pullBound(db) //~ K08001
    val svBad: MutableList<Any?> = pullSelf(sb) //~ K08001
    aBad.size + bBad.size + cBad.size + dbBad.size + svBad.size
}

interface P
interface Q
class C1 : P
open class C2 : P

fun onlyInputTypesLibraryMetadataReject(l: List<C1>, y: C2, nums: MutableList<out Number>): Boolean {
    val badStdlib = listOf("a").contains(1) //~ K10004
    val badIn = 1 in listOf("a") //~ K10004
    val badOut = nums.contains("a") //~ K10004
    val badSmart = if (y is Q) l.contains(y) else false //~ K10004
    val badInSmart = if (y is Q) y in l else false //~ K10004
    return badStdlib || badIn || badOut || badSmart || badInSmart
}
