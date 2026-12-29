//! release: 24
//! verdict: javac 27.0.1.1 reject h=d731b9ccef3432a5 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.implicit.classes,-)@6:1
// ===== file: Script.java =====
class Helper {}

void main() {}
//~^ J27010 compact-source-file-after-member-type-below-release-25
