//! tests: K13003 jar-supertypes
//! verdict: kotlinc 2.4.20 accept h=661db05fab5af4da REDUNDANT_PROJECTION@46:63 REDUNDANT_PROJECTION@55:72 PROPERTY_HIDES_JAVA_FIELD@136:18
// Supertypes from the JDK and the standard library, overridden as kotlinc
// accepts them.
import java.io.OutputStream
import java.io.InputStream
import java.nio.file.FileVisitResult
import java.nio.file.Path
import java.nio.file.SimpleFileVisitor
import java.nio.file.attribute.BasicFileAttributes
import java.util.function.Consumer
import kotlin.coroutines.AbstractCoroutineContextElement
import kotlin.coroutines.CoroutineContext
import kotlin.properties.ReadOnlyProperty
import kotlin.reflect.KProperty

sealed interface Shape<out T> {
    val area: Double
    fun map(): T
}

data class Circle(val r: Double) : Shape<String> {
    override val area: Double get() = r
    override fun map(): String = "c"
}

abstract class Node<N : Node<N>> : Comparable<N> {
    abstract val children: List<N>
    abstract fun visit(action: (N) -> Unit)
}

class Leaf : Node<Leaf>() {
    override val children: List<Leaf> = emptyList()
    override fun visit(action: (Leaf) -> Unit) {}
    override fun compareTo(other: Leaf) = 0
}

typealias Handler = (String) -> Unit

interface Bus {
    fun on(handler: Handler)
    fun <T : Any> get(type: Class<T>): T?
    fun String.decorate(): String
    suspend fun send(vararg values: Int)
    fun all(items: Array<String>, bytes: ByteArray)
    fun nested(map: Map<String, List<Int?>>, sink: Comparable<in Int>) //~ K09018
}

class Local : Bus {
    override fun on(handler: (String) -> Unit) {}
    override fun <U : Any> get(type: Class<U>): U? = null
    override fun String.decorate(): String = this
    override suspend fun send(vararg values: Int) {}
    override fun all(items: Array<String>, bytes: ByteArray) {}
    override fun nested(map: Map<String, List<Int?>>, sink: Comparable<in Int>) {} //~ K09018
}

class Sink : OutputStream() {
    override fun write(b: Int) {}
    override fun write(b: ByteArray, off: Int, len: Int) {}
}

class Source : InputStream() {
    override fun read(): Int = -1
    override fun read(b: ByteArray): Int = -1
}

class Walker : SimpleFileVisitor<Path>() {
    override fun visitFile(file: Path, attrs: BasicFileAttributes): FileVisitResult =
        TODO()
}

class Printer : Consumer<String>, Runnable, AutoCloseable {
    override fun accept(t: String) {}
    override fun run() {}
    override fun close() {}
}

class Cursor : Iterator<Int> {
    override fun hasNext() = false
    override fun next() = 0
}

class Pair2(override val key: String, override val value: Int) : Map.Entry<String, Int>

class Name(val name: String) : AbstractCoroutineContextElement(Key) {
    companion object Key : CoroutineContext.Key<Name>
    override fun toString() = name
    override fun hashCode() = 1
    override fun equals(other: Any?) = false
}

class Lazy1 : ReadOnlyProperty<Any?, String> {
    override fun getValue(thisRef: Any?, property: KProperty<*>): String = ""
}

class Bag : AbstractMap<String, Int>() {
    override val entries: Set<Map.Entry<String, Int>> get() = emptySet()
}

class Ids : AbstractSet<Int>() {
    override val size = 0
    override fun iterator(): Iterator<Int> = Cursor()
}

class Growing : AbstractMutableList<String>() {
    override val size = 0
    override fun get(index: Int) = ""
    override fun set(index: Int, element: String) = element
    override fun add(index: Int, element: String) {}
    override fun removeAt(index: Int) = ""
}

class Words : Sequence<String>, Iterable<String> {
    override fun iterator(): Iterator<String> = emptyList<String>().iterator()
}

class Boom(message: String, override val cause: Throwable?) : Exception(message) {
    override val message: String = message
    override fun fillInStackTrace(): Throwable = this
    override fun getLocalizedMessage(): String = ""
}

class Tick : java.util.TimerTask() {
    override fun run() {}
}

class Loader : ClassLoader() {
    override fun loadClass(name: String?): Class<*> = TODO()
    override fun findClass(name: String): Class<*> = TODO()
}

class Cache : java.util.LinkedHashMap<String, Int>() {
    override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, Int>?): Boolean = false
    override fun get(key: String): Int? = super.get(key)
    override val size: Int get() = 1
}

class Items : java.util.ArrayList<Int>() {
    override fun add(element: Int): Boolean = super.add(element)
    override fun addAll(elements: Collection<Int>): Boolean = true
    override fun contains(element: Int): Boolean = true
}

fun interface Action : Runnable {
    override fun run()
}

interface Animal { val sound: String; fun speak() = println(sound) }
open class Dog : Animal { override val sound = "woof" }
class Puppy : Dog(), Animal
object Cat : Animal { override lateinit var sound: String }
enum class Pet(override val sound: String) : Animal { A("a"); override fun speak() {} }
class Delegating(a: Animal) : Animal by a
class Host { companion object : Animal { override val sound = "" } }
