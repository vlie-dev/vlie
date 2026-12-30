//! language-version: 2.0
//! kotlin-compiler: 2.0.10
//! expect: none
//! verdict: kotlinc 2.0.10 accept h=8e05261b4056d584
import java.util.function.Supplier

fun maybe(): String? = null

fun length(): Int {
    val supplier: Supplier<String> = Supplier { maybe() }
    return supplier.get().length
}
