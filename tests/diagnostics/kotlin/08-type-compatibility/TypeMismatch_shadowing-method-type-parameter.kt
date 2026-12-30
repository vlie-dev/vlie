//! verdict: kotlinc 2.4.20 reject h=3f219fc3d8a8aede INITIALIZER_TYPE_MISMATCH@68:22 INITIALIZER_TYPE_MISMATCH@69:22 INITIALIZER_TYPE_MISMATCH@70:22 INITIALIZER_TYPE_MISMATCH@71:22 INITIALIZER_TYPE_MISMATCH@72:22
//! tests: K08001 shadowing-method-type-parameter
// Generic methods whose type parameter shadows the declaring class's type
// parameter resolve their return type through the method's own type parameter
// across Kotlin source, classpath, local, and anonymous owners, and
// non-generic expression-bodied methods resolve through the shared member
// return reader.
// ===== file: classpath/lib/lib/LibEPR.java =====
package lib;

public abstract class LibEPR {}
// ===== file: classpath/lib/lib/SubLibEPR.java =====
package lib;

public final class SubLibEPR extends LibEPR {}
// ===== file: classpath/lib/lib/LibE1.java =====
package lib;

public class LibE1<T> {
    public <T extends LibEPR> T get(Class<T> clazz) {
        return null;
    }
}
// ===== file: Use.kt =====
package p

import lib.LibE1
import lib.LibEPR
import lib.SubLibEPR

open class EPR
class SubEPR : EPR()

open class E1<T> {
    fun <T : EPR> get(x: T): T = x
    fun id(x: T) = x
}

fun take(f: (SubEPR) -> EPR) {}

fun takeLib(f: (Class<SubLibEPR>) -> LibEPR) {}

fun check(e1: E1<String>, libE1: LibE1<String>) {
    class LocalE1<T> {
        fun <T : EPR> get(x: T): T = x
        fun id(x: T) = x
    }
    val localE1 = LocalE1<String>()
    val anon = object : E1<String>() {
        fun <T : EPR> own(x: T): T = x
        fun ownId(x: String) = x
    }

    val r1: EPR = e1.get(SubEPR())
    val r2: LibEPR = libE1.get(SubLibEPR::class.java) //~ K46001
    val r3: EPR = localE1.get(SubEPR())
    val r4: EPR = anon.own(SubEPR())

    take(e1::get)
    takeLib(libE1::get)
    take(localE1::get)
    take(anon::own)

    val s1: String = e1.id("ok")
    val s2: String = localE1.id("ok")
    val s3: String = anon.ownId("ok")

    val bad1: String = e1.get(SubEPR()) //~ K08001
    val bad2: String = libE1.get(SubLibEPR::class.java) //~ K08001
    val bad3: String = localE1.get(SubEPR()) //~ K08001
    val bad4: String = anon.own(SubEPR()) //~ K08001
    val badExpr: Int = localE1.id("ok") //~ K08001
}
