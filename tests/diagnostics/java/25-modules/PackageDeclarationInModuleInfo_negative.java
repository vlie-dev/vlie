//! tests: J25013 module-declaration-alone
//! expect: none
//! verdict: javac 27.0.1.1 accept h=eeff1ecd439fba12
// ===== file: m/module-info.java =====
import java.lang.Deprecated;
@Deprecated
module m {}
