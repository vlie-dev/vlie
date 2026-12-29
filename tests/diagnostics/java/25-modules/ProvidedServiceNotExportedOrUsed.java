//! tests: J25019 own-service-neither-exported-nor-used
//! verdict: javac 27.0.1.1 accept h=67b6aef3b35a97e8 compiler.warn.service.provided.but.not.exported.or.used@13:5
// ===== file: app/com/app/spi/Codec.java =====
package com.app.spi;

public interface Codec {}
// ===== file: app/com/app/impl/Plain.java =====
package com.app.impl;

public class Plain implements com.app.spi.Codec {}
// ===== file: app/module-info.java =====
module app {
    provides com.app.spi.Codec with com.app.impl.Plain;
    //~^ J25019 own-service-neither-exported-nor-used
}
