//! release: 25
//! verdict: javac 25.0.5 accept h=92bd008b6e108b56
import java.lang.invoke.MethodHandle;

class PolymorphicSignatureStatementContexts {
    Object calls(MethodHandle mh, boolean ready, int k) throws Throwable {
        if (ready) mh.invokeExact();
        else mh.invoke(k);
        while (!ready) mh.invokeExact(k);
        for (mh.invoke(); ready; mh.invokeExact(k)) ready = false;
        switch (k) {
            case 1 -> mh.invokeExact();
            default -> mh.invoke();
        }
        Object chosen = ready ? mh.invokeExact() : mh.invoke(k);
        Object yielded = switch (k) {
            case 1 -> mh.invokeExact();
            default -> mh.invoke();
        };
        return chosen;
    }
}
