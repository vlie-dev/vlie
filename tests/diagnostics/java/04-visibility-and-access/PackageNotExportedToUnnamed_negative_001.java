//! source: 25
//! options: --add-exports java.base/sun.nio.ch=ALL-UNNAMED
//! tests: J04010 platform-package-exported-by-add-exports
//! expect: none
//! verdict: javac 25.0.5 accept h=90d90ee526496e4a
import sun.nio.ch.DirectBuffer;

class PackageNotExportedToUnnamed_negative_001 {
    DirectBuffer b;
    Class<?> c = sun.nio.ch.DirectBuffer.class;
}
