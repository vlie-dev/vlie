//! release: 8
//! verdict: javac 27.0.1.1 accept h=54ad670e2d64d586 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0
import java.lang.invoke.MethodHandle;

class PolymorphicSignatureReleaseEight {
    long read(MethodHandle handle) throws Throwable {
        return (long) handle.invokeExact();
    }
}
