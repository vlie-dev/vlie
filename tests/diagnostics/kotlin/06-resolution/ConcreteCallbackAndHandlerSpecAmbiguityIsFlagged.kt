//! verdict: kotlinc 2.4.20 reject h=8ed0769c787dd9cc OVERLOAD_RESOLUTION_AMBIGUITY@34:9 OVERLOAD_RESOLUTION_AMBIGUITY@36:9 OVERLOAD_RESOLUTION_AMBIGUITY@38:9 OVERLOAD_RESOLUTION_AMBIGUITY@40:9
// ===== file: SamA.java =====
public interface SamA<P, R> {
    R apply(P value);
}
// ===== file: SamB.java =====
public interface SamB<P, R> {
    R apply(P value);
}
// ===== file: MessageHandler.java =====
public interface MessageHandler {
    void handleMessage(Object message);
}
// ===== file: AmbiguousDsl.kt =====
interface SpecA<H : MessageHandler>
interface SpecB<H : MessageHandler>
interface DualSpec<H : MessageHandler> : SpecA<H>, SpecB<H>

interface DualSam : SamA<String, String>, SamB<String, String>

class AmbiguousDsl {
    fun <P : Any, R : Any> transform(callback: SamA<P, R>): Int = 0
    fun <P : Any, R : Any> transform(callback: SamB<P, R>): String = ""

    fun <H : MessageHandler> handle(spec: SpecA<H>, configurer: (() -> Unit)? = null): Int = 0
    fun <H : MessageHandler> handle(spec: SpecB<H>, configurer: (() -> Unit)? = null): String = ""
}
// ===== file: Use.kt =====
fun <H : MessageHandler> probeAmbiguous(
    dsl: AmbiguousDsl,
    sam: DualSam,
    spec: DualSpec<H>,
) {
    dsl.transform(sam) //~ K06008
    dsl.apply {
        transform(sam) //~ K06008
    }
    dsl.handle(spec) //~ K06008
    dsl.apply {
        handle(spec) //~ K06008
    }
}
