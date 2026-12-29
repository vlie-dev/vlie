//! verdict: kotlinc 2.4.20 reject h=0000000000000000 UNRESOLVED_REFERENCE@6:38
package h4
import java.nio.file.Path
class Files(val base: Path) {
    constructor(base: String) : this(Path.of(base))
    fun missing(base: String) = Path.missing(base) //~ K06004 missing-interface-static
}
