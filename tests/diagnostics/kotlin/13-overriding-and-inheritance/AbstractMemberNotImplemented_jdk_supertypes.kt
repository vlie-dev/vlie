//! tests: K13005 jdk-supertypes
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=464dd85e9b3fa822 DEPRECATION@79:21 DEPRECATION@80:38
// Abstract JDK and standard library types, implemented as kotlinc accepts.
class A : java.util.AbstractMap<String, Int>() {
    override val entries: MutableSet<MutableMap.MutableEntry<String, Int>> get() = TODO()
}

class B : java.util.AbstractCollection<String>() {
    override val size: Int get() = 0
    override fun iterator(): MutableIterator<String> = TODO()
}

class C : java.util.AbstractSet<String>() {
    override val size: Int get() = 0
    override fun iterator(): MutableIterator<String> = TODO()
}

class D : java.util.AbstractSequentialList<String>() {
    override val size: Int get() = 0
    override fun listIterator(index: Int): MutableListIterator<String> = TODO()
}

class E : java.util.AbstractQueue<String>() {
    override val size: Int get() = 0
    override fun iterator(): MutableIterator<String> = TODO()
    override fun offer(e: String): Boolean = true
    override fun poll(): String? = null
    override fun peek(): String? = null
}

class F : AbstractMutableMap<String, Int>() {
    override val entries: MutableSet<MutableMap.MutableEntry<String, Int>> get() = TODO()
    override fun put(key: String, value: Int): Int? = null
}

class G : AbstractMutableSet<String>() {
    override val size = 0
    override fun add(element: String) = true
    override fun iterator(): MutableIterator<String> = TODO()
}

class H : java.io.Writer() {
    override fun write(cbuf: CharArray, off: Int, len: Int) {}
    override fun flush() {}
    override fun close() {}
}

class I : java.io.FilterInputStream(TODO()) {
    override fun read(): Int = 0
}

class J : java.util.concurrent.RecursiveTask<Int>() {
    override fun compute(): Int = 0
}

class K : ThreadLocal<String>() {
    override fun initialValue(): String = ""
}

class L : java.util.ResourceBundle() {
    override fun handleGetObject(key: String): Any = ""
    override fun getKeys(): java.util.Enumeration<String> = TODO()
}

class M : java.security.Principal {
    override fun getName(): String = ""
}

class O : java.lang.reflect.InvocationHandler {
    override fun invoke(proxy: Any?, method: java.lang.reflect.Method?, args: Array<out Any>?): Any? = null
}

class P : java.io.FileFilter, java.io.Serializable, Cloneable {
    override fun accept(pathname: java.io.File): Boolean = true
    public override fun clone(): Any = TODO()
}

class Q : java.util.Observer {
    override fun update(o: java.util.Observable, arg: Any?) {}
}

class R : kotlin.coroutines.Continuation<String> {
    override val context: kotlin.coroutines.CoroutineContext get() = TODO()
    override fun resumeWith(result: Result<String>) {}
}

class T : Appendable {
    override fun append(value: Char): Appendable = this
    override fun append(value: CharSequence?): Appendable = this
    override fun append(value: CharSequence?, startIndex: Int, endIndex: Int): Appendable = this
}

class U : java.lang.Appendable {
    override fun append(c: Char): java.lang.Appendable = this
    override fun append(csq: CharSequence): java.lang.Appendable = this
    override fun append(csq: CharSequence, start: Int, end: Int): java.lang.Appendable = this
}

class V : kotlin.ranges.ClosedRange<Int> {
    override val start = 0
    override val endInclusive = 1
}

class W : java.util.logging.Handler() {
    override fun publish(record: java.util.logging.LogRecord) {}
    override fun flush() {}
    override fun close() {}
}
