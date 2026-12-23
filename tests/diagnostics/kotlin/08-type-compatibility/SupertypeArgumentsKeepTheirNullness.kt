//! verdict: kotlinc 2.4.20 reject h=0edbd13f95160f10 INITIALIZER_TYPE_MISMATCH@13:27 INITIALIZER_TYPE_MISMATCH@14:26 INITIALIZER_TYPE_MISMATCH@18:31 INITIALIZER_TYPE_MISMATCH@19:32 INITIALIZER_TYPE_MISMATCH@20:27 INITIALIZER_TYPE_MISMATCH@24:38
// A supertype's type arguments hold null where the clause says so, and nowhere
// else, for a class read through its supertype.
interface Cell<T> { fun get(): T }
abstract class Nullable : Cell<String?>
abstract class Plain : Cell<String>
abstract class Nested : Cell<List<String?>>
abstract class Forwarded<E> : Cell<E?>
fun <T> open(c: Cell<T>): T = c.get()
fun <T : Comparable<T>> larger(a: T, b: T): T = if (a < b) b else a

fun reads(n: Nullable, p: Plain, f: Forwarded<String>) {
    val inherited: String = n.get() //~ K12001
    val inferred: String = open(n) //~ K12001
    val plain: String = open(p)
    val number: Int = larger(1, 2)
    val asNullable: Cell<String?> = n
    val asPlain: Cell<String> = n //~ K08001
    val widened: Cell<String?> = p //~ K08001
    val forwarded: String = f.get() //~ K12001
}
fun nested(n: Nested) {
    val same: Cell<List<String?>> = n
    val stripped: Cell<List<String>> = n //~ K08001
}
