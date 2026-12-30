//! tests: K12004 classifier-qualifier-distinct-receivers
//! verdict: kotlinc 2.5.0 reject h=f4ceb07f1705029d UNSAFE_CALL@17:64 UNSAFE_CALL@18:60 UNSAFE_CALL@19:61 UNSAFE_CALL@20:65 SMARTCAST_IMPOSSIBLE@21:50
// ===== file: owners.kt =====
package qualifiers
object Obj { var text: String? = "" }
class Outer {
    companion object Named { val data: String? = "" }
}
enum class Entry(val text: String?) { A(""), B(null) }
// ===== file: use.kt =====
package usage
import qualifiers.Obj
import qualifiers.Outer
import qualifiers.Outer.Named.data as importedData
import qualifiers.Entry
import qualifiers.Entry.A as FIRST
fun namedRead(): Int = if (Outer.data != null) Outer.Named.data.length else 0 //~ K12004 classifier-qualifier-distinct-receivers
fun classRead(): Int = if (importedData != null) Outer.data.length else 0 //~ K12004 classifier-qualifier-distinct-receivers
fun enumImport(): Int = if (Entry.A.text != null) FIRST.text.length else 0 //~ K12004 classifier-qualifier-distinct-receivers
fun enumDistinct(): Int = if (Entry.A.text != null) Entry.B.text.length else 0 //~ K12004 classifier-qualifier-distinct-receivers
fun mutableObject(): Int = if (Obj.text != null) Obj.text.length else 0 //~ K17001 qualified-leaf
