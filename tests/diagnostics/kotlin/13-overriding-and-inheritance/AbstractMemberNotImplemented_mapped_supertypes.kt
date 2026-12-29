//! tests: K13005 mapped-supertypes
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=7d9eea115431cbd6
class Names : java.util.AbstractList<String>() {
    override val size: Int get() = 0
    override fun get(index: Int): String = ""
}

class Extended : java.util.ArrayList<String>()

class Table : java.util.HashMap<String, Int>()

class Failure(override val message: String) : RuntimeException()

class Ordering : java.util.Comparator<String> {
    override fun compare(a: String?, b: String?): Int = 0
}

class Text(private val value: String) : CharSequence {
    override val length: Int get() = value.length
    override fun get(index: Int): Char = value[index]
    override fun subSequence(startIndex: Int, endIndex: Int): CharSequence = value
}

class Figure : Number() {
    override fun toByte(): Byte = 0
    override fun toShort(): Short = 0
    override fun toInt(): Int = 0
    override fun toLong(): Long = 0
    override fun toFloat(): Float = 0f
    override fun toDouble(): Double = 0.0
}

class Empty : AbstractList<String>() {
    override val size: Int get() = 0
    override fun get(index: Int): String = ""
}

class Worker : Thread() {
    override fun run() {}
}

enum class Level : Runnable {
    LOW;

    override fun run() {}
}

interface Repo<T> {
    fun <K> find(key: K): T?
    fun all(vararg keys: T): List<T>
}

class Strings : Repo<String> {
    override fun <Q> find(key: Q): String? = null
    override fun all(vararg keys: String): List<String> = keys.toList()
}
