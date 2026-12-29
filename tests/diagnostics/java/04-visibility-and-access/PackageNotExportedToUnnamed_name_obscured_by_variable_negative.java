//! source: 27
//! tests: J04010 package-name-obscured-by-a-variable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ea16cd5cfd910f55
// ===== file: Use.java =====
// A variable named `sun` obscures the package `sun` (JLS 6.4.2), so
// `sun.nio.ch.DirectBuffer::address` reads fields of the parameter and names
// no class of the unexported `sun.nio.ch`.
class Use {
    java.util.function.LongSupplier use(Root sun) {
        return sun.nio.ch.DirectBuffer::address;
    }

    long read(Root sun) {
        return sun.nio.ch.DirectBuffer.address();
    }
}

class Root {
    Nio nio;
}

class Nio {
    Ch ch;
}

class Ch {
    Buffer DirectBuffer;
}

class Buffer {
    long address() {
        return 0;
    }
}
