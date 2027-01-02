//! tests: J33021 system-module-resolved
//! source: 27
//! options: --add-exports java.sql/java.sql=m --add-reads m=java.sql
//! expect: none
//! verdict: javac 27.0.1.1 accept h=2e118b5b00c175f7
// ===== file: m/module-info.java =====
module m {
    requires java.sql;
}
