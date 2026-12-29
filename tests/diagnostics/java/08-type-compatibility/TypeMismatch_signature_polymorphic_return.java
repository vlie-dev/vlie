//! release: 25
//! xlint: cast,unchecked
//! from: netty/common/src/main/java/io/netty/util/internal/PlatformDependent0.java
//! verdict: javac 25.0.5 reject h=5aeb205810a21a04 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@11:38 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@12:45 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@13:41 compiler.warn.prob.found.req(compiler.misc.unchecked.cast.to.type,-)@15:58 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@16:25
import java.lang.invoke.MethodHandle;
import java.lang.invoke.VarHandle;
import java.util.List;

class PolymorphicSignatureReturnTarget {
    int calls(MethodHandle mh, VarHandle vh) throws Throwable {
        int assigned = mh.invokeExact(); //~ J08001 signature-polymorphic-assignment
        int invalid = (int) vh.compareAndSet(null, 1, 2); //~ J08007 fixed-boolean-return
        Object noValue = (Object) vh.set(1); //~ J08007 fixed-void-return
        boolean success = (boolean) vh.compareAndSet(null, 1, 2);
        List<String> list = (List<String>) mh.invokeExact(); //~ J09012 erased-polymorphic-result
        return mh.invoke(); //~ J08001 signature-polymorphic-return
    }
}
