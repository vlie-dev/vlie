//! tests: K06004 nullable-java-generic-call-chain-finally
//! expect: none
//! verdict: kotlinc 2.4.21 accept h=b05f10425741a544
//! language-version: 2.0
import java.util.concurrent.Executors

@Suppress("K46001")
fun readMap(): Map<String, String> {
    val executor = Executors.newSingleThreadExecutor()
    val result = try {
        executor.submit<Map<String, String>?> { null }.get()
    } finally {
        executor.shutdown()
    }
    return result.orEmpty()
}
