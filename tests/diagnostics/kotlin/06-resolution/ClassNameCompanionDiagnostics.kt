//! verdict: kotlinc 2.4.20 reject h=9fdfeca2ce001634 NO_VALUE_FOR_PARAMETER@10:26 FUNCTION_EXPECTED@12:23 UNRESOLVED_REFERENCE@15:24 UNRESOLVED_REFERENCE@17:23 UNRESOLVED_REFERENCE_WRONG_RECEIVER@20:25 UNRESOLVED_REFERENCE@23:22
// ===== file: J.java =====
public class J {
    public static int count;
}
// ===== file: a.kt =====
// A static member keeps its own diagnostics beside a companion object, which
// takes neither its arguments nor its name.
enum class Version { ONE; companion object { val x = 1 } }
fun argument() = Version.valueOf()
//~^ K11002 static-argument-beside-companion
fun entry() = Version.ONE()
//~^ K06007 entry-beside-companion
enum class Bare { ONE }
fun bareEntry() = Bare.ONE()
//~^ K06004 entry-without-companion
fun staticField() = J.count()
//~^ K06004 static-field-without-companion
val String.extension: Int get() = 1
fun onString() = String.extension
//~^ K06011 extension-on-instance-of-builtin
class Nests { companion object { class Inner } }
fun nested() = Nests.Inner()
//~^ K06004 companion-nested-class
