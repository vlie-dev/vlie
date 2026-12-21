//! options: --limit-modules java.base
//! tests: J25045 module-outside-limit-modules
//! verdict: javac 25.0.5 reject h=5a3e07a22ae2ed9b compiler.err.import.module.does.not.read.unnamed@4:1
import module java.compiler;
//~^ J25045 module-outside-limit-modules

class C {}
