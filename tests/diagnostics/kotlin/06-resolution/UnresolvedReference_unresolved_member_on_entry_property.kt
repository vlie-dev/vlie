//! verdict: kotlinc 2.4.20 reject h=05ddc065c83ba187 UNRESOLVED_REFERENCE@17:47
// ===== file: version.kt =====
package e.util
class BuildNumber(val productCode: String)
enum class Version(val buildNumber: Int) {
    ONE(1);
    companion object {
        val buildNumber: BuildNumber get() = BuildNumber("x")
    }
}
// ===== file: use.kt =====
// A read through the enum's name takes the companion property, not the entry
// property of the same name, which only an entry has.
package e.ui
import e.util.Version
fun f(): String = Version.buildNumber.productCode
fun entry(): String = Version.ONE.buildNumber.productCode
//~^ K06004 unresolved-member-on-entry-property
