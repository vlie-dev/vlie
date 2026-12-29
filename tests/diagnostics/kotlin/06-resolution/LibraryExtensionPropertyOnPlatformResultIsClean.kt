//! verdict: kotlinc 2.4.20 accept h=3ee6e6f1aeda4ddd
import java.nio.file.Path
import kotlin.io.path.extension
import kotlin.io.path.name
import kotlin.io.path.nameWithoutExtension

fun byMethod(p: Path): String = p.resolve("a").name //~ K46001
fun byGetter(p: Path): String = p.parent.name //~ K46001
fun chained(p: Path): String = p.resolve("a").normalize().extension //~ K46001
//~^ K46001
fun typed(p: Path): String {
    val child: Path = p.resolve("a") //~ K46001
    return child.nameWithoutExtension
}
