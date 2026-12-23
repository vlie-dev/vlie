//! tests: J33021 module-options-name-unknown-modules
//! source: 25
//! options: --add-exports undefModule/undefPackage=ALL-UNNAMED --add-reads java.base=noSuch
//! compilation: J33021 J33021
//! verdict: javac 25.0.5 accept h=0342b774abfde324 compiler.warn.module.for.option.not.found@0:0 compiler.warn.module.for.option.not.found@0:0
class UnknownModules {
}
