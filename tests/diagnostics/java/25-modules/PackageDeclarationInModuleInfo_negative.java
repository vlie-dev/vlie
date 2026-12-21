//! tests: J25013 module-declaration-alone
//! expect: none
//! verdict: javac 25.0.5 accept h=eeff1ecd439fba12
// ===== file: m/module-info.java =====
import java.lang.Deprecated;
@Deprecated
module m {}
