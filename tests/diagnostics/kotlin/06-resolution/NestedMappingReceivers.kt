//! tests: K46001 nested-platform-receivers
//! tests: K06004 nested-mapping-receivers
//! verdict: kotlinc 2.4.20 accept h=58718d76987e1ce4
import java.io.File
class Entry(val value: String)
class Wrapper(val value: Entry?)
class Spec<T> {
    fun <U> map(read: (T) -> U, write: (U) -> T): Spec<U> = Spec()
}
interface Factory<T, U> {
    fun create(value: T): U
    fun unwrap(value: U): T
}
fun listSpec(): Spec<List<Wrapper>> = Spec()
fun <T, U> Factory<T, U>.convert(read: (Wrapper) -> T?, write: (T) -> Wrapper) =
    listSpec().map({ it.mapNotNull(read).map(::create) }, { it.map(::unwrap).map(write) })
fun files(path: File) = path.listFiles()?.map { it.name }?.firstOrNull { it.isNotBlank() }
//                                              ^ K46001
//                                                                       ^ K46001
fun filePath(path: File?): String? = path?.listFiles()?.firstOrNull()?.absolutePath
class Pairing<A, B>(val decode: (A) -> B, val encode: (B) -> A) {
    operator fun invoke(input: A): B = decode(input)
}
fun <T> convertEntries(pairing: Pairing<Entry, T>) = listSpec().map(
    { it.mapNotNull { it.value }.map { pairing(it) } },
    { it.map { Wrapper(pairing.encode(it)) } }
)

class Record(val expires: Long)
fun Record.expiresWithin(now: Long): Boolean = expires < now
fun refresh(stored: java.util.concurrent.atomic.AtomicReference<Record>, time: Long): Record? {
    val current = stored.get()
    return when {
        current != null && !current.expiresWithin(time) -> current
        else -> null
    }
}
fun interface Provider<T> : () -> T
class Service<T>(private val provider: Provider<T>) : Provider<T> by provider {
    fun execute(): T = invoke()
}
