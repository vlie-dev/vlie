//! tests: J33021 module-within-limit-modules
//! source: 27
//! options: --limit-modules java.sql --add-exports java.sql/java.sql=ALL-UNNAMED
//! expect: none
//! verdict: javac 27.0.1.1 accept h=11baff5e21c7baa0
class WithinLimit {
}
