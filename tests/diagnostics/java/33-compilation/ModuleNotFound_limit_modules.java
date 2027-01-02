//! tests: J25001 limit-modules-names-an-absent-module
//! options: --limit-modules java.sql,noSuch
//! compilation: J25001
//! verdict: javac 27.0.1.1 reject h=b74b2eefd1b3f181 compiler.err.module.not.found@0:0
class AbsentLimit {
}
