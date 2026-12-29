//! release: 11
//! kotlin-module-name: suspendresults
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6bdb0afac4b5d2cd
// ===== file: Throw.kt =====
internal suspend fun suspendAndThrow(t: Throwable): Nothing = throw t
// ===== file: Use.java =====
import kotlin.coroutines.Continuation;

final class Response<T> {}

final class Use<T> {
    Object adapt(Exception e, Continuation<Response<T>> continuation) {
        return ThrowKt.suspendAndThrow(e, continuation);
    }
}
