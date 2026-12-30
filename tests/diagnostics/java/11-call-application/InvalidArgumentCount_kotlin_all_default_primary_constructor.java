//! tests: J11001 too-few-arguments
//! kotlin-module-name: models
//! verdict: javac 27.0.1.1 reject h=28a4a4924f411c7c compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.constructor)@14:25
// ===== file: Models.kt =====
class Defaults(val name: String? = null, val count: Int? = null)
abstract class Generic<T>(val value: T? = null)
abstract class Two<T, R>(val value: T? = null, val second: R? = null)
class Required(val name: String, val count: Int? = null)
// ===== file: UseDefaults.java =====
class UseDefaults {
    Defaults direct = new Defaults();
    Generic<Object> generic = new Generic<>() {};
    static class Derived extends Two<Void, String> {}
    Required required = new Required();
//                      ^ J11001 too-few-arguments
}
