//! tests: K08001 branch-common-supertype-commutative
//! verdict: kotlinc 2.4.20 reject h=ecbcf545edb55ac0 INITIALIZER_TYPE_MISMATCH@22:25 INITIALIZER_TYPE_MISMATCH@23:25 INITIALIZER_TYPE_MISMATCH@35:28 INITIALIZER_TYPE_MISMATCH@36:28 INITIALIZER_TYPE_MISMATCH@42:29 INITIALIZER_TYPE_MISMATCH@43:29 INITIALIZER_TYPE_MISMATCH@61:25 INITIALIZER_TYPE_MISMATCH@62:25 INITIALIZER_TYPE_MISMATCH@68:29 INITIALIZER_TYPE_MISMATCH@69:29 INITIALIZER_TYPE_MISMATCH@75:29 INITIALIZER_TYPE_MISMATCH@76:29 INITIALIZER_TYPE_MISMATCH@82:27 INITIALIZER_TYPE_MISMATCH@83:27 INITIALIZER_TYPE_MISMATCH@89:31 INITIALIZER_TYPE_MISMATCH@90:31 INITIALIZER_TYPE_MISMATCH@96:28 INITIALIZER_TYPE_MISMATCH@97:28 INITIALIZER_TYPE_MISMATCH@103:28 INITIALIZER_TYPE_MISMATCH@104:28 INITIALIZER_TYPE_MISMATCH@112:23 INITIALIZER_TYPE_MISMATCH@113:23
// Common supertype of distinct generic branches is order-independent,
// merges shared ancestor arguments, and follows Kotlin top/nullability rules.
open class Animal
class Dog : Animal()
class Cat : Animal()
interface Seq<out T>
interface Bag<out T> : Seq<T>
class Queue<out T> : Bag<T>
class Arr<out T> : Bag<T>
class Alpha
class Beta

fun commutative(flag: Boolean, q: Queue<Dog>, qn: Queue<Dog>?, a: Arr<Cat>, an: Arr<Cat>?) {
    val ab = if (flag) q else a
    val ba = if (flag) a else q
    val first: Bag<Animal> = ab
    val second: Bag<Animal> = ba
    val seq1: Seq<Animal> = ab
    val seq2: Seq<Animal> = ba
    val badAb: Bag<Dog> = ab //~ K08001
    val badBa: Bag<Dog> = ba //~ K08001

    val whenAb = when {
        flag -> q
        else -> a
    }
    val whenBa = when {
        flag -> a
        else -> q
    }
    val whenOk1: Bag<Animal> = whenAb
    val whenOk2: Bag<Animal> = whenBa
    val whenBad1: Bag<Dog> = whenAb //~ K08001
    val whenBad2: Bag<Dog> = whenBa //~ K08001

    val elvisAb = qn ?: a
    val elvisBa = an ?: q
    val elvisOk1: Bag<Animal> = elvisAb
    val elvisOk2: Bag<Animal> = elvisBa
    val elvisBad1: Bag<Dog> = elvisAb //~ K08001
    val elvisBad2: Bag<Dog> = elvisBa //~ K08001
}

fun <T, U : Animal> kotlinRules(
    flag: Boolean,
    a: Alpha,
    an: Alpha?,
    b: Beta,
    t: T,
    u: U,
    dog: Dog,
    intVal: Int,
    longVal: Long,
) {
    val topAb = if (flag) a else b
    val topBa = if (flag) b else a
    val top1: Any = topAb
    val top2: Any = topBa
    val showTop1: Alpha = topAb //~ K08001
    val showTop2: Alpha = topBa //~ K08001

    val topNullAb = if (flag) an else b
    val topNullBa = if (flag) b else an
    val topNull1: Any? = topNullAb
    val topNull2: Any? = topNullBa
    val showTopNull1: Alpha = topNullAb //~ K08001
    val showTopNull2: Alpha = topNullBa //~ K08001

    val fromNullAb = if (flag) null else a
    val fromNullBa = if (flag) a else null
    val fromNull1: Alpha? = fromNullAb
    val fromNull2: Alpha? = fromNullBa
    val showFromNull1: Beta = fromNullAb //~ K08001
    val showFromNull2: Beta = fromNullBa //~ K08001

    val boundedAb = if (flag) u else dog
    val boundedBa = if (flag) dog else u
    val bounded1: Animal = boundedAb
    val bounded2: Animal = boundedBa
    val showBounded1: Dog = boundedAb //~ K08001
    val showBounded2: Dog = boundedBa //~ K08001

    val unboundedAb = if (flag) t else a
    val unboundedBa = if (flag) a else t
    val unbounded1: Any? = unboundedAb
    val unbounded2: Any? = unboundedBa
    val showUnbounded1: Alpha = unboundedAb //~ K08001
    val showUnbounded2: Alpha = unboundedBa //~ K08001

    val numAb = if (flag) intVal else longVal
    val numBa = if (flag) longVal else intVal
    val numOk1: Number = numAb
    val numOk2: Number = numBa
    val badWidening1: Long = numAb //~ K08001
    val badWidening2: Long = numBa //~ K08001

    val nullLitAb = if (flag) null else 1
    val nullLitBa = if (flag) 1 else null
    val nullLitOk1: Int? = nullLitAb
    val nullLitOk2: Int? = nullLitBa
    val showNullLit1: Beta = nullLitAb //~ K08001
    val showNullLit2: Beta = nullLitBa //~ K08001

    val fnDog: (Int) -> Dog = { Dog() }
    val fnCat: (Int) -> Cat = { Cat() }
    val fnAb = if (flag) fnDog else fnCat
    val fnBa = if (flag) fnCat else fnDog
    val fnOk1: (Int) -> Animal = fnAb
    val fnOk2: (Int) -> Animal = fnBa
    val showFn1: Beta = fnAb //~ K08001
    val showFn2: Beta = fnBa //~ K08001
}
