//! tests: K13007 unresolved-supertype
//! tests: K13008 unresolved-supertype
//! no-stdlib-modules: client
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=2ed7e1d24962cba0
// ===== file: Model.kt =====
// MODULE: model
class Model
// ===== file: Types.kt =====
// MODULE: client -> model
class ApiFailure : IllegalStateException()
class Items : AbstractList<String>() {
    override val size = 0
    override fun get(index: Int): String = throw IndexOutOfBoundsException()
}
// ===== file: Overrides.kt =====
// MODULE: client -> model
interface Api {
    val error: Throwable
    fun items(): List<String>
    fun failures(): List<Throwable>
}
abstract class Implementation : Api {
    abstract override val error: ApiFailure
    abstract override fun items(): Items
    abstract override fun failures(): List<ApiFailure>
}
