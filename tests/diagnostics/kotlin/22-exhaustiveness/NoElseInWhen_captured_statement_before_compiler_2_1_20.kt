//! language-version: 2.1
//! kotlin-compiler: 2.1.10
//! expect: none
//! verdict: kotlinc 2.1.10 accept h=0d5ef4f7e9df158f
import java.util.concurrent.atomic.AtomicReference

enum class Mode { READ, WRITE }
open class Box<T>(val value: T) {
    fun get(): T = value
    fun orNull(): T? = value
    fun <R> with(other: R): T = value
    operator fun invoke(): T = value
}
class Sub<T>(value: T) : Box<T>(value)
class Bounded<T : Mode>(val value: T)
class Outer<T>(val value: T) {
    inner class Inner {
        val held: T get() = value
    }
}
class Holder<T>(val items: List<T>, val make: () -> T)
fun <T> Box<T>.extension(): T = value
val <T> Box<T>.extended: T get() = value
fun <T> unwrap(box: Box<T>): T = box.value

fun library(modes: AtomicReference<out Mode>) {
    when (modes.get()) {
        Mode.READ -> {}
    }
}
fun javaProperty(modes: AtomicReference<out Mode>) {
    when (modes.acquire) {
        Mode.READ -> {}
    }
}
fun function(box: Box<out Mode>) {
    when (box.get()) {
        Mode.READ -> {}
    }
}
fun property(box: Box<out Mode>) {
    when (box.value) {
        Mode.READ -> {}
    }
}
fun safeCall(box: Box<out Mode>?) {
    when (box?.value) {
        Mode.READ -> {}
    }
}
fun nullable(box: Box<out Mode>) {
    when (box.orNull()) {
        Mode.READ -> {}
    }
}
fun generic(box: Box<out Mode>) {
    when (box.with(1)) {
        Mode.READ -> {}
    }
}
fun invoked(box: Box<out Mode>) {
    when (box()) {
        Mode.READ -> {}
    }
}
fun declared(box: Box<out Mode>) {
    when (val mode = box.value) {
        Mode.READ -> {}
    }
}
fun inherited(box: Sub<out Mode>) {
    when (box.value) {
        Mode.READ -> {}
    }
}
fun star(box: Bounded<*>) {
    when (box.value) {
        Mode.READ -> {}
    }
}
fun enclosing(inner: Outer<out Mode>.Inner) {
    when (inner.held) {
        Mode.READ -> {}
    }
}
fun implicit(box: Box<out Mode>) {
    with(box) {
        when (value) {
            Mode.READ -> {}
        }
    }
}
fun Box<out Mode>.receiver() {
    when (value) {
        Mode.READ -> {}
    }
}
fun indexed(modes: MutableList<out Mode>) {
    when (modes[0]) {
        Mode.READ -> {}
    }
}
fun array(modes: Array<out Mode>) {
    when (modes[0]) {
        Mode.READ -> {}
    }
}
fun variable(vararg modes: Mode) {
    when (modes.get(0)) {
        Mode.READ -> {}
    }
}
fun chained(holder: Holder<out Mode>) {
    when (holder.items[0]) {
        Mode.READ -> {}
    }
}
fun held(holder: Holder<out Mode>) {
    when (holder.make()) {
        Mode.READ -> {}
    }
}
fun extensionFunction(box: Box<out Mode>) {
    when (box.extension()) {
        Mode.READ -> {}
    }
}
fun extensionProperty(box: Box<out Mode>) {
    when (box.extended) {
        Mode.READ -> {}
    }
}
fun argument(box: Box<out Mode>) {
    when (unwrap(box)) {
        Mode.READ -> {}
    }
}
fun narrowed(box: Box<out Any>) {
    if (box.value is Mode) when (box.value) {
        Mode.READ -> {}
    }
}
