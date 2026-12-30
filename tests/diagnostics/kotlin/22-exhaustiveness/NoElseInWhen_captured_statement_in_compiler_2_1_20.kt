//! language-version: 2.1
//! kotlin-compiler: 2.1.21
//! tests: K22006 captured-statement
//! verdict: kotlinc 2.1.21 reject h=e396ac9841854cbc NO_ELSE_IN_WHEN@27:5 NO_ELSE_IN_WHEN@32:5 NO_ELSE_IN_WHEN@37:5 NO_ELSE_IN_WHEN@42:5 NO_ELSE_IN_WHEN@47:5 NO_ELSE_IN_WHEN@52:5 NO_ELSE_IN_WHEN@57:5 NO_ELSE_IN_WHEN@62:5 NO_ELSE_IN_WHEN@67:5 NO_ELSE_IN_WHEN@72:5 NO_ELSE_IN_WHEN@77:5 NO_ELSE_IN_WHEN@82:5 NO_ELSE_IN_WHEN@88:9 NO_ELSE_IN_WHEN@94:5 NO_ELSE_IN_WHEN@99:5 NO_ELSE_IN_WHEN@104:5 NO_ELSE_IN_WHEN@109:5 NO_ELSE_IN_WHEN@114:5 NO_ELSE_IN_WHEN@119:5 NO_ELSE_IN_WHEN@124:5 NO_ELSE_IN_WHEN@129:5 NO_ELSE_IN_WHEN@134:5 NO_ELSE_IN_WHEN@139:28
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
    when (modes.get()) { //~ K22006 captured-statement
        Mode.READ -> {}
    }
}
fun javaProperty(modes: AtomicReference<out Mode>) {
    when (modes.acquire) { //~ K22006 captured-statement
        Mode.READ -> {}
    }
}
fun function(box: Box<out Mode>) {
    when (box.get()) { //~ K22006 captured-statement
        Mode.READ -> {}
    }
}
fun property(box: Box<out Mode>) {
    when (box.value) { //~ K22006 captured-statement
        Mode.READ -> {}
    }
}
fun safeCall(box: Box<out Mode>?) {
    when (box?.value) { //~ K22006 captured-statement
        Mode.READ -> {}
    }
}
fun nullable(box: Box<out Mode>) {
    when (box.orNull()) { //~ K22006 captured-statement
        Mode.READ -> {}
    }
}
fun generic(box: Box<out Mode>) {
    when (box.with(1)) { //~ K22006 captured-statement
        Mode.READ -> {}
    }
}
fun invoked(box: Box<out Mode>) {
    when (box()) { //~ K22006 captured-statement
        Mode.READ -> {}
    }
}
fun declared(box: Box<out Mode>) {
    when (val mode = box.value) { //~ K22006 captured-statement
        Mode.READ -> {}
    }
}
fun inherited(box: Sub<out Mode>) {
    when (box.value) { //~ K22006 captured-statement
        Mode.READ -> {}
    }
}
fun star(box: Bounded<*>) {
    when (box.value) { //~ K22006 captured-statement
        Mode.READ -> {}
    }
}
fun enclosing(inner: Outer<out Mode>.Inner) {
    when (inner.held) { //~ K22006 captured-statement
        Mode.READ -> {}
    }
}
fun implicit(box: Box<out Mode>) {
    with(box) {
        when (value) { //~ K22006 captured-statement
            Mode.READ -> {}
        }
    }
}
fun Box<out Mode>.receiver() {
    when (value) { //~ K22006 captured-statement
        Mode.READ -> {}
    }
}
fun indexed(modes: MutableList<out Mode>) {
    when (modes[0]) { //~ K22006 captured-statement
        Mode.READ -> {}
    }
}
fun array(modes: Array<out Mode>) {
    when (modes[0]) { //~ K22006 captured-statement
        Mode.READ -> {}
    }
}
fun variable(vararg modes: Mode) {
    when (modes.get(0)) { //~ K22006 captured-statement
        Mode.READ -> {}
    }
}
fun chained(holder: Holder<out Mode>) {
    when (holder.items[0]) { //~ K22006 captured-statement
        Mode.READ -> {}
    }
}
fun held(holder: Holder<out Mode>) {
    when (holder.make()) { //~ K22006 captured-statement
        Mode.READ -> {}
    }
}
fun extensionFunction(box: Box<out Mode>) {
    when (box.extension()) { //~ K22006 captured-statement
        Mode.READ -> {}
    }
}
fun extensionProperty(box: Box<out Mode>) {
    when (box.extended) { //~ K22006 captured-statement
        Mode.READ -> {}
    }
}
fun argument(box: Box<out Mode>) {
    when (unwrap(box)) { //~ K22006 captured-statement
        Mode.READ -> {}
    }
}
fun narrowed(box: Box<out Any>) {
    if (box.value is Mode) when (box.value) { //~ K22006 captured-statement
        Mode.READ -> {}
    }
}
