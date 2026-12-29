//! tests: J33021 module-options-name-unknown-modules
//! source: 27
//! options: --add-exports undefModule/undefPackage=ALL-UNNAMED --add-reads java.base=noSuch
//! compilation: J33021 J33021
//! verdict: javac 27.0.1.1 accept h=b8868333aec4ea6d compiler.warn.module.for.option.not.found@0:0 compiler.warn.module.for.option.not.found@0:0
class UnknownModules {
}
