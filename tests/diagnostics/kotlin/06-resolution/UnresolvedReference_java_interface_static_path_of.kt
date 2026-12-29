//! tests: K06004 java-interface-static-path-of
//! verdict: kotlinc 2.4.20 reject h=4131302f061ae904 UNRESOLVED_REFERENCE@7:38
package h4
import java.nio.file.Path
class Files(val base: Path) {
    constructor(base: String) : this(Path.of(base))
    fun missing(base: String) = Path.missing(base) //~ K06004 missing-interface-static
}
