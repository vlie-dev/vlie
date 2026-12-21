//! tests: J33020 add-reads-for-a-system-module-with-release
//! release: 11
//! options: --add-reads java.base=java.compiler
//! compilation: J33020
//! verdict: javac 25.0.5 reject h=55bb42f7fd624eb8 compiler.err.add.reads.with.release@0:0
class AddReadsRelease {
}
