//! tests: K13007 java-type-parameter
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=f300b5f5eb0d2d7c
// ===== file: Row.java =====
public interface Row {
    <T> T get(int index, Class<T> type);
}
// ===== file: Definition.java =====
public interface Definition {
    <T> T getAttribute(java.util.List<T> option);
}
// ===== file: Use.kt =====
class RowMock(private val value: Any?) : Row {
    @Suppress("UNCHECKED_CAST")
    override fun <T> get(index: Int, type: Class<T>): T? = value as T?
}

class AnyDefinition(private val level: Any?) : Definition {
    @Suppress("UNCHECKED_CAST")
    override fun <T> getAttribute(option: List<T?>): T? = level as? T
}
