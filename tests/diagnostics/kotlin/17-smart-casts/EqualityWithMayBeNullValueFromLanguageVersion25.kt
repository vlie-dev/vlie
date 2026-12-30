//! language-version: 2.5
//! tests: K12004 equality-with-platform-value
//! tests: K12004 equality-with-nullable-bound
//! verdict: kotlinc 2.5.0 reject h=428bc98ac4a7ee46 UNSAFE_CALL@16:61 UNSAFE_CALL@17:79 UNSAFE_CALL@19:28 UNSAFE_CALL@22:67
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

fun javaObject(x: Node?) { if (x?.kind == JavaKinds.TOKEN) x.use() } //~ K12004 equality-with-platform-value
fun javaPlatform(x: Address?): String = if (x?.scheme == JavaKinds.PLATFORM) x.host else "" //~ K12004 equality-with-platform-value
fun javaEntry(x: Address?): String = when (x?.scheme) {
    JavaKinds.PLATFORM -> x.host //~ K12004 equality-with-platform-value
    else -> ""
}
fun <T> generic(x: Address?, t: T): String = if (x?.scheme == t) x.host else "" //~ K12004 equality-with-nullable-bound
