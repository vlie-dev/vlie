//! tests: J25001 add-modules-names-a-module
//! options: --add-modules java.sql,ALL-SYSTEM --limit-modules java.base
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d00c63a20104efeb
// The limit hides java.sql, and --add-modules brings it back.
class PresentRoot {
}
