//! verdict: kotlinc 2.4.20 accept h=c7bca066a7ab68e7
//! tests: K11003 java-lambda-result-against-kotlin-generic-target
// ===== file: k/Util.kt =====
package k

import java.util.concurrent.Callable
import java.util.concurrent.Future

fun <T> submit(task: Callable<T>): Future<T>? = null
// ===== file: Use.java =====
// A Kotlin generic function, read through its Java projection, is inferred
// with its assignment target, as the same declaration in Java source is.
import java.util.concurrent.Future;

class Use {
    void target() {
        Future<Integer> d = k.UtilKt.submit(() -> "x"); //~ J10002 lambda-result-against-target-for-every-declaration-origin
        Future<String> f = k.UtilKt.submit(() -> "x");
    }
}
