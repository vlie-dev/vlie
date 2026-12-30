//! tests: K11003 hidden-receiver-property-getter
//! at: K46001@25:17 K46001@33:53 K46001@34:5 K46001@37:57
//! verdict: kotlinc 2.4.20 accept h=1b5fe032ada4cecb
// ===== file: ValueProvider.java =====
public interface ValueProvider<T> {
    T get();
}
// ===== file: ValueProperty.java =====
public interface ValueProperty<T> extends ValueProvider<T> {}
// ===== file: JavaOwner.java =====
public interface JavaOwner {
    ValueProperty<String> getLabel();
}
// ===== file: Use.kt =====
class Builder(private val label: String) {
    fun ownLabel(): Char = with(this) { label.get(0) }
}

abstract class Parent {
    abstract val label: ValueProperty<String>
}

abstract class Child : Parent() {
    fun construct(builder: Builder): String = with(builder) {
        require(label.get().isNotEmpty())
        val entry = mapOf(label.get() to 1)
        val entries = buildList { add(label.get() to 2) }
        if (entries.isEmpty()) throw IllegalArgumentException(label.get())
        "${label.get()}: ${entry.size}"
    }
}

fun JavaOwner.synthetic(builder: Builder): String = with(builder) {
    label.get()
}

fun nested(builder: Builder, outside: Parent): String = with(outside) {
    with(builder) { label.get() }
}
