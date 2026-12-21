//! release: 25
//! xlint: cast,unchecked
//! from: netty/common/src/main/java/io/netty/util/internal/VarHandleFactory.java
//! verdict: javac 25.0.5 reject h=2206c642681a01a1 compiler.err.cant.apply.symbol(compiler.misc.varargs.argument.mismatch,kindname.method)@18:11 compiler.err.cant.apply.symbol(compiler.misc.varargs.argument.mismatch,kindname.method)@19:11 compiler.err.void.not.allowed.here@20:19
import java.lang.invoke.MethodHandle;
import java.lang.invoke.VarHandle;

class PolymorphicSignatureInvocation {
    void calls(MethodHandle mh, VarHandle vh, Object[] array) throws Throwable {
        mh.invokeExact();
        int i = (int) (mh.invoke(array, 0));
        Object value = vh.getVolatile(array, i);
        boolean changed = vh.compareAndSet(array, i, null, value);
        vh.set(array, i, changed);
        mh.invokeExact(null);
        mh.invokeExact(array);
        vh.getAndSet(array, 0, (Runnable) this::run);
        mh.invokeExact(() -> 1); //~ J11004 signature-polymorphic-lambda
        mh.invoke(this::run); //~ J11004 signature-polymorphic-method-reference
        vh.get(run()); //~ J01072 signature-polymorphic-void-argument
    }

    void run() {}
}
