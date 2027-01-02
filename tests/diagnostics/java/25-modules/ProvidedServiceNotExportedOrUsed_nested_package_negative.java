//! tests: J25019 foreign-service-in-a-nested-package
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1237d94e382047f2
// ===== file: n/module-info.java =====
module n { exports app.spi; }
// ===== file: n/app/spi/Codec.java =====
package app.spi; public interface Codec {}
// ===== file: m/app/Impl.java =====
package app; public class Impl implements app.spi.Codec {}
// ===== file: m/module-info.java =====
// The service's package starts with the name of a package of this module.
module m {
    requires n;
    provides app.spi.Codec with app.Impl;
}
