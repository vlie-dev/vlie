//! tests: K06004 nullable-java-generic-call-chain-direct
//! expect: none
//! verdict: kotlinc 2.4.21 accept h=1feaf1980b05c98f
//! language-version: 2.0
import java.util.concurrent.Executors

@Suppress("K46001")
fun readMap(): Map<String, String> {
    val result = Executors.newSingleThreadExecutor()
        .submit<Map<String, String>?> { null }.get()
    return result.orEmpty()
}

fun typed(result: Map<String, String>?): Map<String, String> = result.orEmpty()
