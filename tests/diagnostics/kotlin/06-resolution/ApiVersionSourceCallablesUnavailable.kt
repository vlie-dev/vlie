//! verdict: kotlinc 2.4.20 reject h=351baf1edbf185dd UNRESOLVED_REFERENCE@45:32 UNRESOLVED_REFERENCE@49:13 UNRESOLVED_REFERENCE@50:13 UNRESOLVED_REFERENCE@51:13 UNRESOLVED_REFERENCE@52:18 UNRESOLVED_REFERENCE@53:18 UNRESOLVED_REFERENCE@54:15 UNRESOLVED_REFERENCE@55:15 UNRESOLVED_REFERENCE@56:15 UNRESOLVED_REFERENCE@58:7 UNRESOLVED_REFERENCE@59:13 TOO_MANY_ARGUMENTS@60:26 UNRESOLVED_REFERENCE@61:13 UNRESOLVED_REFERENCE@62:21
//! language-version: 2.2
//! api-version: 2.0
@SinceKotlin("2.1")
fun topNew(): Int = 1

@SinceKotlin("2.1")
val topProp: Int = 2

@SinceKotlin("2.0.20")
fun patchedNew(): Int = 1

@SinceKotlin("2.1")
fun String.extNew(): Int = length

@SinceKotlin("2.1")
val String.extProp: Int
    get() = length

class Box(val x: Int)

@SinceKotlin("2.1")
typealias NewBoxAlias = Box

class OnlyNewCtor @SinceKotlin("2.1") constructor(val x: Int)

class MixedCtor(val x: Int) {
    @SinceKotlin("2.1")
    constructor(a: Int, b: Int) : this(a + b)
}

class Holder {
    @SinceKotlin("2.1")
    fun memberNew(): Int = 1

    @SinceKotlin("2.1")
    val onlyNew: Int = 2

    @get:SinceKotlin("2.1")
    val getterOnly: Int = 3

    @set:SinceKotlin("2.1")
    var setterOnly: Int = 4

    fun callOwnHidden(): Int = memberNew() //~ K06004
}

fun check(h: Holder) {
    val a = topNew() //~ K06004
    val b = topProp //~ K06004
    val p = patchedNew() //~ K06004
    val c = "hi".extNew() //~ K06004
    val d = "hi".extProp //~ K06004
    val e = h.memberNew() //~ K06004
    val f = h.onlyNew //~ K06004
    val g = h.getterOnly //~ K06004
    val ok = h.setterOnly
    h.setterOnly = ok + 1 //~ K06004
    val k = OnlyNewCtor(1) //~ K06004
    val m = MixedCtor(1, 2) //~ K11002
    val t = NewBoxAlias(1) //~ K06004
    val r = Holder::memberNew //~ K06004
}
