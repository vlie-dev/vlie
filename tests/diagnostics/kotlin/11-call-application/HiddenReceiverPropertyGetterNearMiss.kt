//! verdict: kotlinc 2.4.20 reject h=4b7c7fa87f2af882 NO_VALUE_FOR_PARAMETER@13:15 TOO_MANY_ARGUMENTS@17:19 INVISIBLE_REFERENCE@22:5
// ===== file: ValueProvider.java =====
public interface ValueProvider<T> {
    T get();
}
// ===== file: Use.kt =====
class VisibleBuilder(val label: String)
class HiddenBuilder(private val label: String)
abstract class Owner {
    abstract val label: ValueProvider<String>

    fun visible(builder: VisibleBuilder) = with(builder) {
        label.get() //~ K11002
    }

    fun wrongProviderArity(builder: HiddenBuilder) = with(builder) {
        label.get(0) //~ K11002
    }
}

fun hiddenOnly(builder: HiddenBuilder): String = with(builder) {
    label //~ K04002
}
