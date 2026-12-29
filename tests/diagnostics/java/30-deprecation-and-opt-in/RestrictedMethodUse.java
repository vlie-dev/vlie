//! xlint: restricted
//! tests: J30004 restricted-method-call
//! tests: J30004 restricted-method-reference
//! verdict: javac 27.0.1.1 accept h=691c53c6f956f9ad compiler.warn.restricted.method@10:15 compiler.warn.restricted.method@12:16 compiler.warn.restricted.method@14:34 compiler.warn.restricted.method@16:30
import java.lang.foreign.MemorySegment;
import java.util.function.Consumer;

class Native {
    void run(MemorySegment segment) {
        System.loadLibrary("x");
        //~^ J30004 restricted-method-call
        segment.reinterpret(10);
        //~^ J30004 restricted-method-call
        Runnable r = () -> System.load("/x");
        //~^ J30004 restricted-method-call
        Consumer<String> c = System::load;
        //~^ J30004 restricted-method-reference
    }
}
