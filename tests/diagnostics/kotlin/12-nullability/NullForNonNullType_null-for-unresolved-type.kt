//! tests: K12002 null-for-unresolved-type
//! verdict: kotlinc 2.4.20 reject h=23530c72b871eabd UNRESOLVED_IMPORT@3:12 UNRESOLVED_REFERENCE@4:26 UNRESOLVED_REFERENCE@5:16 UNRESOLVED_REFERENCE@6:17
import com.absent.Logger //~ K03001
class Holder(val logger: Logger? = null) { //~ K06001
    val other: Logger = null //~ K06001 no-second-report-for-the-null
    fun find(): Logger { return null } //~ K06001
}
