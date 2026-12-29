//! expect: none
//! tests: K17001 nullable-use
// A smart cast of a mutable property is reported only where the use needs it:
// a parameter that takes the property's own nullable type, `!!`, `?:` and
// `?.` read it unnarrowed.
import java.util.concurrent.ExecutionException
class Task {
    var error: Throwable? = null
    var suffix: String? = null
    fun get(): String { if (error != null) throw ExecutionException(error); return "" }
    fun wrapped(): String { if (error != null) throw RuntimeException(error); return "" }
    fun asserted(path: String?): Boolean = suffix != null && (path?.endsWith(suffix!!) == true)
    fun elvis(): Int { if (suffix != null) return (suffix ?: "").length; return 0 }
    fun safe(): Int? { if (suffix != null) return suffix?.length; return 0 }
}
class Outer { class Nested { var error: Throwable? = null
    fun get(): String { if (error != null) throw ExecutionException(error); return "" } } }
