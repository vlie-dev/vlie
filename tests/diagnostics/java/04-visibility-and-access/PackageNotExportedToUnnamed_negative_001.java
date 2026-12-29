//! source: 27
//! options: --add-exports java.base/sun.nio.ch=ALL-UNNAMED
//! tests: J04010 platform-package-exported-by-add-exports
//! expect: none
//! verdict: javac 27.0.1.1 accept h=556d2d2c52c0476e
import sun.nio.ch.DirectBuffer;

class PackageNotExportedToUnnamed_negative_001 {
    DirectBuffer b;
    Class<?> c = sun.nio.ch.DirectBuffer.class;
}
