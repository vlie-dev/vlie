//! tests: J33021 module-outside-limit-modules
//! source: 27
//! options: --limit-modules java.base --add-exports java.sql/java.sql=ALL-UNNAMED
//! compilation: J33021
//! verdict: javac 27.0.1.1 accept h=7b6a9d5a7c43af85 compiler.warn.module.for.option.not.found@0:0
class OutsideLimit {
}
