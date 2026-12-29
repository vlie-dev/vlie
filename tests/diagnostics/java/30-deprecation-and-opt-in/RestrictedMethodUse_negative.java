//! xlint: restricted
//! tests: J30004 unrestricted-methods
//! expect: none
//! verdict: javac 27.0.1.1 accept h=66f24b0ded340de3
import java.lang.foreign.MemorySegment;

class Native {
    long run(MemorySegment segment) {
        System.getProperty("x");
        return segment.byteSize();
    }

    void load(String name) {}

    void go() {
        load("x");
    }
}
