//! language-version: 2.4
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=4acb6db8128b0288
// ===== file: JavaKinds.java =====
public class JavaKinds {
    public static final String PLATFORM = System.getProperty("file");
    public static final Object TOKEN = new Object();
}
// ===== file: Use.kt =====
class Kind
class Node(val kind: Kind)
fun Node.use() = Unit
class Address(val scheme: String, val host: String)

fun javaObject(x: Node?) { if (x?.kind == JavaKinds.TOKEN) x.use() }
fun javaPlatform(x: Address?): String = if (x?.scheme == JavaKinds.PLATFORM) x.host else ""
fun javaEntry(x: Address?): String = when (x?.scheme) {
    JavaKinds.PLATFORM -> x.host
    else -> ""
}
fun <T> generic(x: Address?, t: T): String = if (x?.scheme == t) x.host else ""
