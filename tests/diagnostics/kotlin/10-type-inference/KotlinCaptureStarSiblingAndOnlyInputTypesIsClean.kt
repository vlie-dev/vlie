//! expect: none
//! verdict: kotlinc 2.5.0 accept h=a4b0075265e58f2a RETURN_VALUE_NOT_USED@28:42 RETURN_VALUE_NOT_USED@62:73
// Regression for #665 (Kotlin captured types), #3329 (star-projection sibling
// bounds), and #3330 (OnlyInputTypes with smart-cast intersections and stdlib
// metadata).

fun <T> first(l: MutableList<T>): T = l[0]
fun <T> swap(l: MutableList<T>) {
    val x = l[0]
    l[0] = x
}
fun <T> addTo(l: MutableList<T>, v: T) {
    l.add(v)
}
fun <T> idList(l: MutableList<T>): MutableList<T> = l

fun kotlinCapturesClean(
    l: MutableList<*>,
    nums: MutableList<out Number>,
    ints: MutableList<in Int>,
) {
    swap(l)
    val a: Any? = first(l)
    val n: Number = first(nums)
    addTo(ints, 1)
    val mOut: MutableList<out Any?> = idList(l)
    val mStar: MutableList<*> = idList(l)
    a.hashCode() + n.toInt() + mOut.size + mStar.size
}

class Dep<K, out V : MutableList<K>>(val v: V)
fun <T : MutableList<*>> pull(d: Dep<*, T>): T = d.v

class DepBound<K : Number, out V : MutableList<K>>(val v: V)
fun <T : MutableList<*>> pullBound(d: DepBound<*, T>): T = d.v

class DepContra<K, out V : MutableList<in K>>(val v: V)
fun <T : MutableList<*>> pullContra(d: DepContra<*, T>): T = d.v

class SelfBox<T : MutableList<T>>(val v: T)
fun <T : MutableList<T>> pullSelf(s: SelfBox<T>): T = s.v

fun starSiblingsClean(
    dStar: Dep<*, *>,
    dOut: Dep<out Number, *>,
    dIn: Dep<in Int, *>,
    db: DepBound<*, *>,
    dcStar: DepContra<*, *>,
    dcIn: DepContra<in Int, *>,
    dcOut: DepContra<out Number, *>,
    sb: SelfBox<*>,
) {
    val a: MutableList<out Any?> = pull(dStar)
    val b: MutableList<out Number> = pull(dOut)
    val c: MutableList<in Int> = pull(dIn)
    c.add(1)
    val bv: MutableList<out Number> = pullBound(db)
    val dc1: MutableList<*> = pullContra(dcStar)
    val dc2: MutableList<in Int> = pullContra(dcIn)
    val dc3: MutableList<*> = pullContra(dcOut)
    val sv: MutableList<*> = pullSelf(sb)
    a.size + b.size + c.size + bv.size + dc1.size + dc2.size + dc3.size + sv.size
}

interface P
interface Q
class C1 : P

fun onlyInputTypesSmartCastAndStdlibClean(
    l: List<C1>,
    x: P,
    starList: List<*>,
    numList: MutableList<out Number>,
    num: Number,
): Boolean {
    val a = if (x is Q) l.contains(x) && (x in l) else false
    val b = listOf("a").contains("b") && ("a" in listOf("a"))
    val c = starList.contains("a") && numList.contains(num)
    return a && b && c
}
