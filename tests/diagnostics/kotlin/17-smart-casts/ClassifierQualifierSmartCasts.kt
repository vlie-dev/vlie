//! tests: K12004 classifier-qualifier-smart-cast
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=83ee3a16b5bd04c4
// ===== file: owners.kt =====
package qualifiers
object Obj { val text: String? = ""; val action: (() -> String)? = { "" } }
class Outer {
    object Nested { val text: String? = "" }
    companion object Named {
        val data: String? = ""
        val action: (() -> String)? = { "" }
    }
}
enum class Entry(val text: String?) { A(""), B(null) }
// ===== file: use.kt =====
package usage
import qualifiers.Obj
import qualifiers.Obj as Other
import qualifiers.Obj.text as importedText
import qualifiers.Obj.action as importedAction
import qualifiers.Outer
import qualifiers.Outer.Named as Named
import qualifiers.Outer.Named.data as importedData
import qualifiers.Entry
import qualifiers.Entry.A as FIRST
fun objectRead(): Int = if (Obj.text != null) Other.text.length else 0
fun importedRead(): Int = if (Obj.text != null) importedText.length else 0
fun importedGuard(): Int = if (importedText != null) Obj.text.length else 0
fun nestedRead(): Int = if (Outer.Nested.text != null) Outer.Nested.text.length else 0
fun classRead(): Int = if (Outer.data != null) Outer.data.length else 0
fun namedRead(): Int = if (Outer.Named.data != null) Named.data.length else 0
fun namedImport(): Int = if (Named.data != null) importedData.length else 0
fun enumRead(): Int = if (Entry.A.text != null) Entry.A.text.length else 0
fun enumImport(): Int = if (FIRST.text != null) FIRST.text.length else 0
fun classCall(): Int = if (Outer.action != null) Outer.action().length else 0
fun namedCall(): Int = if (Outer.Named.action != null) Outer.Named.action().length else 0
fun importedCall(): Int = if (Obj.action != null) importedAction().length else 0
fun importedCallGuard(): Int = if (importedAction != null) Obj.action().length else 0
