//! tests: K10003 nested-indexed-generic-call
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=4f0b762c4e4f6e7f
object Bag {
    operator fun <T> get(vararg values: T): List<T> = values.toList()
    operator fun <T> plus(value: T): List<T> = listOf(value)
}

object LambdaBag {
    operator fun <T> get(producer: () -> T): List<T> = listOf(producer())
}

object IntBox {
    operator fun get(value: Int): Int = value
    operator fun plus(value: Int): Int = value
    operator fun set(index: Int, value: Int) {}
    operator fun set(row: Int, col: Int, value: Int) {}
}

object WriteBag {
    operator fun <T> set(index: T, value: T) {}
}

object ListBox {
    operator fun get(values: List<Int>): Int = values.size
    operator fun contains(values: List<Int>): Boolean = values.isNotEmpty()
}

fun <T : Number> Bag.wrap(values: List<T>): List<T> = values
fun <T : Number> Bag.wrap2d(values: List<List<T>>): List<List<T>> = values
fun <T> emptyValue(): T = TODO()
fun <T> emptyItems(): List<T> = emptyList()

fun indexed(): List<Int> = Bag[1, 2, 3]
fun nestedMulti(): Int = Bag.wrap(Bag[1, 2, 3])[0]
fun nestedSingle(): Int = Bag.wrap(Bag[1])[0]
fun nested2dMulti(): Int = Bag.wrap2d(Bag[Bag[1, 2], Bag[3, 4]])[0][0]
fun nested2dSingle(): Int = Bag.wrap2d(Bag[Bag[1]])[0][0]
fun readArray(a: Array<Int>): Int = a[emptyValue()]

fun operatorArgsInBlock(a: Array<Int>) {
    val idx: Int = IntBox[emptyValue()]
    val listSize: Int = ListBox[emptyItems()]
    val expectedIdx: List<List<Int>> = Bag[emptyItems()]
    val multiIdx: List<Int> = Bag[emptyValue(), 1]
    val plusParam: Int = IntBox + emptyValue()
    val plusExpected: List<List<Int>> = Bag + emptyItems()
    val contained: Boolean = emptyItems() in ListBox
    val lambdaIndexed: List<Int> = LambdaBag[{ emptyValue() }]
    val lambdaNested: Int = Bag.wrap(LambdaBag[{ 1 }])[0]
    val concat: String = "a" + emptyValue()
    IntBox[emptyValue()] = 1
    IntBox[emptyValue(), 1] = 2
    WriteBag[emptyValue()] = 1
    a[emptyValue()] = 1
}
