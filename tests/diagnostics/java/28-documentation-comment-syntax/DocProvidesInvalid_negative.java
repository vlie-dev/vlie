//! tests: J28030 module-provides-and-uses
//! tests: J28031 module-provides-and-uses
//! tests: J28032 service-found
//! expect: none
//! options: -Xdoclint:reference
//! verdict: javac 25.0.5 accept h=b5a865509dc06af8

// ===== file: negative/module-info.java =====
/** Holds.
 * @uses java.lang.Runnable
 * @provides java.lang.Thread a thread
 */
module negative {}
