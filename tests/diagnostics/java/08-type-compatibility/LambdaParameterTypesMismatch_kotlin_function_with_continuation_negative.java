//! tests: J08026 kotlin-function-with-continuation
//! expect: none
//! verdict: javac 27.0.1.1 accept h=53aa870d2e9e2deb
// A Java lambda for a `kotlin.jvm.functions.Function2` whose second argument
// is a `Continuation` declares both of its parameters: Java sees the
// `FunctionN` itself, not the Kotlin `suspend` function type it encodes
// (REQ-6896). junit's `runBlocking(context, (scope, continuation) -> ..)` in
// `KotlinFunctionUtils` is the shape. The two Kotlin types are declared here
// so javac reads them as the class files declare them.
// ===== file: kotlin/coroutines/Continuation.java =====
package kotlin.coroutines;

public interface Continuation<T> {
    void resumeWith(Object result);
}
// ===== file: kotlin/jvm/functions/Function2.java =====
package kotlin.jvm.functions;

public interface Function2<P1, P2, R> {
    R invoke(P1 p1, P2 p2);
}
// ===== file: p/Coroutines.java =====
package p;

import kotlin.coroutines.Continuation;
import kotlin.jvm.functions.Function2;

class Coroutines {
    static <T> T runBlocking(Function2<? super String, ? super Continuation<? super T>, ?> block) {
        return null;
    }

    static Object run() {
        return runBlocking((scope, continuation) -> "done");
    }
}
