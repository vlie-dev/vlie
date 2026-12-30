//! tests: J25019 service-exported-used-or-foreign
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f86b055a52503635
// ===== file: app/com/app/spi/Codec.java =====
package com.app.spi;

public interface Codec {}
// ===== file: app/com/app/local/Hook.java =====
package com.app.local;

public interface Hook {}
// ===== file: app/com/app/impl/Plain.java =====
package com.app.impl;

public class Plain implements com.app.spi.Codec, com.app.local.Hook, Runnable {
    public void run() {}
}
// ===== file: app/module-info.java =====
module app {
    exports com.app.spi;
    uses com.app.local.Hook;
    provides com.app.spi.Codec with com.app.impl.Plain;
    provides com.app.local.Hook with com.app.impl.Plain;
    provides java.lang.Runnable with com.app.impl.Plain;
}
