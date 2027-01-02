//! options: --limit-modules java.sql
//! tests: J25001 requires-module-within-limit-modules
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4154aad3a977ca6b
// ===== file: m/module-info.java =====
module m {
    requires java.base;
    requires java.sql;
    requires static java.logging;
}
