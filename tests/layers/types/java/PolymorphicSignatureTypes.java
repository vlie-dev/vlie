//! release: 25
//! verdict: javac 25.0.5 accept h=a94fbae06ec4a1b0
import java.lang.invoke.MethodHandle;
import java.lang.invoke.VarHandle;
import java.util.ArrayList;
import java.util.Collections;

class PolymorphicSignatureTypes {
    void calls(MethodHandle mh, VarHandle vh) throws Throwable {
        mh.invokeExact(42);
        Object value = mh.invoke();
        long offset = (long) (mh.invokeExact(value));
        String s = (String) vh.getVolatile(value, offset);
        vh.compareAndSet(value, offset, null, s);
        vh.set(value, offset, s);
        mh.invokeExact(Collections.emptyList());
        vh.set(value, offset, new ArrayList<>());
    }
}
