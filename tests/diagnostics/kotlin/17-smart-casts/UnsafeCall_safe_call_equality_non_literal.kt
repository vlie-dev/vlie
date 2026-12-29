//! verdict: kotlinc 2.4.20 accept h=a850f3d1b093f782
//! expect: none
//! tests: K12004 safe-call-equality-non-literal
// ===== file: JavaKinds.java =====
public class JavaKinds {
    public static final String FILE = "file";
    public static final String PLATFORM = System.getProperty("file");
    public static final Object TOKEN = new Object();
}
// ===== file: Use.kt =====
class Kind
class Node(val kind: Kind)
fun Node.use() = Unit
fun consume(node: Node) = node.use()
object Kinds { val COMMA: Kind = Kind() }

fun property(x: Node?) { if (x?.kind == Kinds.COMMA) x.use() }
fun parameter(x: Node?, k: Kind) { if (x?.kind == k) consume(x) }
fun call(x: Node?, k: () -> Kind) { if (x?.kind == k()) x.use() }
fun javaObject(x: Node?) { if (x?.kind == JavaKinds.TOKEN) x.use() }
fun loop(start: Node?, k: Kind) {
    var current = start
    while (current?.kind == k) {
        consume(current)
        current = null
    }
}
fun identity(x: Node?, k: Kind) { if (x?.kind === k) x.use() }
fun continuation(x: Node?, k: Kind) {
    if (x?.kind != k) return
    x.use()
}
fun shortCircuit(x: Node?, k: Kind): Boolean = x?.kind == k && x.kind === k
fun entry(x: Node?, k: Kind) { when (x?.kind) { k -> x.use(); else -> Unit } }

class Address(val scheme: String, val host: String)
fun javaConstant(x: Address?): String = if (x?.scheme == JavaKinds.FILE) x.host else ""
fun javaPlatform(x: Address?): String = if (x?.scheme == JavaKinds.PLATFORM) x.host else ""
fun javaEntry(x: Address?): String = when (x?.scheme) {
    JavaKinds.PLATFORM -> x.host
    else -> ""
}
fun <T> generic(x: Address?, t: T): String = if (x?.scheme == t) x.host else ""

fun takesAny(a: Any) = a
fun <T : CharSequence?> literalForward(t: T): Any = if (t == "x") takesAny(t) else ""
fun <T : CharSequence?> literalReverse(t: T): Any = if ("x" == t) takesAny(t) else ""
fun <T : Any?> literalUnequal(t: T): Any = if (t != "x") "" else takesAny(t)
fun <T : CharSequence?> literalEntry(t: T): Any = when (t) { "x" -> takesAny(t); else -> "" }
fun <T : CharSequence?> literalEmpty(t: T): Any = if (t == "") takesAny(t) else ""
fun <T : CharSequence?> literalRaw(t: T): Any = if (t == """x""") takesAny(t) else ""
