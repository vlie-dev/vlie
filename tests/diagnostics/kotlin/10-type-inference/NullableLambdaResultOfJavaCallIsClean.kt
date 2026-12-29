//! tests: K10005 nullable-lambda-result
//! varies: the lambda's result is a Java string, or null in one of its branches.
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=5433d3f9edb68326
// ===== file: Row.java =====
public interface Row {
    String getString(int index);

    int getInt(int index);
}
// ===== file: Use.kt =====
fun <T : Any> exec(statement: String, transform: (Row) -> T?): List<T?>? = null

fun ofJava(numbers: Boolean): String? {
    val actual = exec("a") {
        if (numbers) it.getInt(1).toString() else it.getString(1)
    }?.singleOrNull()
    return actual
}

fun ofBranches(present: Boolean): String? = exec("a") { if (present) it.getInt(1).toString() else null }?.singleOrNull()
